// Settings → Server: the state of a server's administration page.
//
// Everything here goes through the shell's `admin_call`, which names an
// operation and holds the administrator's token itself; nothing in this file
// has a path or a token to leak. And nothing in it calls the vault's own door
// (`api.call`): the page is the server's, not anybody's data, which is a
// property `admin.test.mjs` checks by reading the sources.
//
// # "Locked" here is not the lock screen
//
// A `locked` answer from an admin route means the *server's own* vault is
// shut -- shared model keys and backup settings are sealed there -- not the
// person's. So these failures never go through `handle`/`quietly`, which would
// send the window to the lock screen; they set `systemLocked`, and the Models
// and Backups sections say what to do on the server.
//
// # What a failure means
//
// `unauthorized`: the server no longer accepts the token (revoked, or a new
// server). The page asks for a new one and does not forget the old: a flaky
// network must not log the administrator out. Anything else is `error`.
//
// # The one-time code
//
// An invitation's code is shown once. It lives in `invited` until the card is
// dismissed and in nothing else; `reset()` drops it too.

import { api, isWeb, mobileShell } from './api'
import { adminOps, adminVisible, codeOf, removedSentence } from './admin'
import type {
  AdminDevice,
  AdminHealth,
  AdminOp,
  AdminToken,
  AdminUser,
  AdminWhoami,
  BackupOverview,
  Invited,
  Removed,
  UsageOverview,
} from './admin'
import { errorMessage } from './errors'
import { app } from './state.svelte'
import type { ModelSettings, ModelSettingsView, ModelSlot } from './types'

/** How often the people and the header are read again while the page is open. */
export const ADMIN_POLL_MS = 15_000

class AdminState {
  /** Asked of the shell, and said by it without any network. */
  supported = $state(false)
  held = $state(false)

  health = $state<AdminHealth | null>(null)
  users = $state<AdminUser[]>([])
  /** The people have been read at least once, so an empty list is real. */
  usersRead = $state(false)
  tokens = $state<AdminToken[]>([])
  models = $state<ModelSettingsView | null>(null)
  backups = $state<BackupOverview | null>(null)
  usage = $state<UsageOverview | null>(null)
  /** A person's devices, read when their row is opened. */
  devices = $state<Record<string, AdminDevice[]>>({})

  /** The invitation just made; its code is shown once and dropped on dismiss. */
  invited = $state<Invited | null>(null)
  /** What the last removal left behind, said once. */
  notice = $state<string | null>(null)

  error = $state<string | null>(null)
  /** The server no longer accepts the token this computer holds. */
  needsToken = $state(false)
  /** The server's own vault is shut: models and backup settings are unreadable. */
  systemLocked = $state(false)
  /** The server answered that it has no administration. */
  notOffered = $state(false)
  /** Why the last pasted token was refused. */
  tokenError = $state<string | null>(null)
  busy = $state(false)

  #watching = 0
  #timer: ReturnType<typeof setInterval> | null = null
  /** The connection the data belongs to, so another one starts clean. */
  #connection: string | null = null

  /** Whether Settings draws the Server tab. */
  get visible(): boolean {
    return adminVisible({
      sharedServer: app.onSharedServer,
      web: isWeb,
      mobile: mobileShell,
      supported: this.supported,
      held: this.held,
    })
  }

  /** Whether the page is reading the server on a timer right now. */
  get polling(): boolean {
    return this.#timer !== null
  }

  /** Everything the page holds, gone: another connection, a forgotten token. */
  reset(): void {
    this.health = null
    this.users = []
    this.usersRead = false
    this.tokens = []
    this.models = null
    this.backups = null
    this.usage = null
    this.devices = {}
    this.invited = null
    this.notice = null
    this.error = null
    this.needsToken = false
    this.systemLocked = false
    this.notOffered = false
    this.tokenError = null
  }

  /**
   * Ask the shell whether this window can offer the page and holds a token:
   * cheap, no network. Called when Settings opens and when the connection
   * changes, and a different connection starts from nothing.
   */
  async refresh(): Promise<void> {
    const id = app.remote?.id ?? null
    if (id !== this.#connection) {
      this.#connection = id
      this.reset()
    }
    if (!app.onSharedServer) {
      this.supported = false
      this.held = false
      return
    }
    try {
      const status = await api.adminStatus()
      this.supported = status.supported
      this.held = status.held
    } catch {
      this.supported = false
      this.held = false
    }
  }

  /** A failure, put where the page says it. Never the lock screen. */
  #fail(e: unknown): void {
    switch (codeOf(e)) {
      case 'unauthorized':
        this.needsToken = true
        return
      case 'locked':
        this.systemLocked = true
        return
      default:
        this.error = errorMessage(e)
    }
  }

  /** One request, with a failure put away rather than thrown. `null` on failure. */
  async #send<T>(op: AdminOp): Promise<T | null> {
    try {
      const answer = await api.adminCall<T>(op)
      this.needsToken = false
      return answer
    } catch (e) {
      this.#fail(e)
      return null
    }
  }

  // ── Reads ──────────────────────────────────────────────────────────

  async loadHealth(): Promise<void> {
    try {
      this.health = await api.adminCall<AdminHealth>(adminOps.health())
      this.needsToken = false
      this.notOffered = false
      this.error = null
    } catch (e) {
      const code = codeOf(e)
      if (code === 'not_found' || code === 'unsupported') this.notOffered = true
      else this.#fail(e)
    }
  }

  async loadUsers(): Promise<void> {
    const answer = await this.#send<{ users: AdminUser[] }>(adminOps.users())
    if (!answer) return
    this.users = answer.users
    this.usersRead = true
    this.error = null
  }

  async loadTokens(): Promise<void> {
    const answer = await this.#send<{ tokens: AdminToken[] }>(adminOps.tokens())
    if (answer) this.tokens = answer.tokens
  }

  async loadModels(): Promise<void> {
    const answer = await this.#send<ModelSettingsView>(adminOps.models())
    if (!answer) return
    this.models = answer
    this.systemLocked = false
  }

  async loadBackups(): Promise<void> {
    const answer = await this.#send<BackupOverview>(adminOps.backups())
    if (answer) this.backups = answer
  }

  async loadUsage(): Promise<void> {
    const answer = await this.#send<UsageOverview>(adminOps.usage())
    if (answer) this.usage = answer
  }

  async loadAll(): Promise<void> {
    await Promise.all([
      this.loadHealth(),
      this.loadUsers(),
      this.loadTokens(),
      this.loadModels(),
      this.loadBackups(),
      this.loadUsage(),
    ])
  }

  /** One round of the timer: the people and the header, unless the window is hidden. */
  async tick(): Promise<void> {
    if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return
    await Promise.all([this.loadUsers(), this.loadHealth()])
  }

  /**
   * The page opened: read everything, then keep the people and the header
   * fresh every fifteen seconds while the window is shown. Returns what the
   * page calls when it closes; the timer stops with the last one.
   */
  watch(): () => void {
    this.#watching += 1
    if (this.#watching === 1) {
      void this.loadAll()
      this.#timer = setInterval(() => void this.tick(), ADMIN_POLL_MS)
    }
    let closed = false
    return () => {
      if (closed) return
      closed = true
      this.#watching = Math.max(0, this.#watching - 1)
      if (this.#watching === 0 && this.#timer) {
        clearInterval(this.#timer)
        this.#timer = null
      }
    }
  }

  // ── People ─────────────────────────────────────────────────────────

  /** Invite somebody. The code comes back once, in `invited`. */
  async invite(
    handle: string,
    opts: { displayName?: string; days?: number; host?: string } = {},
  ): Promise<Invited | null> {
    this.busy = true
    try {
      const made = await this.#send<Invited>(adminOps.invite(handle, opts))
      if (made) {
        this.invited = made
        await this.loadUsers()
      }
      return made
    } finally {
      this.busy = false
    }
  }

  /** A new code for somebody still invited, or whose code ran out. */
  async reinvite(handle: string, host?: string): Promise<Invited | null> {
    this.busy = true
    try {
      const made = await this.#send<Invited>(adminOps.reinvite(handle, host))
      if (made) {
        this.invited = made
        await this.loadUsers()
      }
      return made
    } finally {
      this.busy = false
    }
  }

  /** The invitation card put away: the code is not kept anywhere. */
  dismissInvite(): void {
    this.invited = null
  }

  async #setState(op: AdminOp): Promise<boolean> {
    this.busy = true
    try {
      const user = await this.#send<AdminUser>(op)
      if (!user) return false
      this.users = this.users.map((u) => (u.handle === user.handle ? user : u))
      void this.loadHealth()
      return true
    } finally {
      this.busy = false
    }
  }

  disable(handle: string): Promise<boolean> {
    return this.#setState(adminOps.disable(handle))
  }

  enable(handle: string): Promise<boolean> {
    return this.#setState(adminOps.enable(handle))
  }

  /** Remove somebody from the directory. Their files stay on the server, and the notice says where. */
  async remove(handle: string): Promise<Removed | null> {
    this.busy = true
    try {
      const removed = await this.#send<Removed>(adminOps.remove(handle))
      if (!removed) return null
      this.users = this.users.filter((u) => u.handle !== handle)
      delete this.devices[handle]
      this.notice = removedSentence(removed)
      void this.loadHealth()
      return removed
    } finally {
      this.busy = false
    }
  }

  clearNotice(): void {
    this.notice = null
  }

  async loadDevices(handle: string): Promise<void> {
    const answer = await this.#send<{ devices: AdminDevice[] }>(adminOps.devices(handle))
    if (answer) this.devices = { ...this.devices, [handle]: answer.devices }
  }

  async revokeDevice(handle: string, deviceId: string): Promise<boolean> {
    this.busy = true
    try {
      const done = await this.#send<{ ok: boolean }>(adminOps.revokeDevice(handle, deviceId))
      if (!done) return false
      await Promise.all([this.loadDevices(handle), this.loadUsers()])
      return true
    } finally {
      this.busy = false
    }
  }

  // ── Tokens ─────────────────────────────────────────────────────────

  /**
   * Revoke one administrator's token. Revoking the one this computer uses
   * needs `force`, and afterwards this computer holds nothing: the page goes
   * away with it.
   */
  async revokeToken(id: string): Promise<boolean> {
    const current = this.tokens.find((t) => t.id === id)?.current === true
    this.busy = true
    try {
      const done = await this.#send<{ ok: boolean }>(adminOps.revokeToken(id, current))
      if (!done) return false
      if (current) await this.forget()
      else await this.loadTokens()
      return true
    } finally {
      this.busy = false
    }
  }

  /**
   * Keep an administrator's token. The shell checks it with the server first
   * and stores it only if it is accepted; it is not kept here. `null` with
   * `tokenError` saying why otherwise.
   */
  async setToken(token: string): Promise<AdminWhoami | null> {
    this.tokenError = null
    this.busy = true
    try {
      const who = await api.setAdminToken(token)
      this.held = true
      this.supported = true
      this.needsToken = false
      return who
    } catch (e) {
      this.tokenError =
        codeOf(e) === 'unauthorized' ? 'The server does not accept that token.' : errorMessage(e)
      return null
    } finally {
      this.busy = false
    }
  }

  /** Forget the token on this computer. Nothing is revoked on the server. */
  async forget(): Promise<void> {
    try {
      await api.clearAdminToken()
    } catch (e) {
      this.error = errorMessage(e)
      return
    }
    this.held = false
    this.reset()
  }

  // ── Shared models ──────────────────────────────────────────────────

  /** Save the shared models. Answers the view the server holds afterwards. */
  async saveModels(settings: ModelSettings): Promise<boolean> {
    this.busy = true
    try {
      const view = await this.#send<ModelSettingsView>(adminOps.saveModels(settings))
      if (!view) return false
      this.models = view
      this.systemLocked = false
      return true
    } finally {
      this.busy = false
    }
  }

  /** Store a key for the endpoint a slot points at. It is sent and forgotten: the view says only that it is there. */
  async setModelKey(tier: ModelSlot, key: string): Promise<boolean> {
    this.busy = true
    try {
      const view = await this.#send<ModelSettingsView>(adminOps.setModelKey(tier, key))
      if (!view) return false
      this.models = view
      return true
    } finally {
      this.busy = false
    }
  }

  async clearModelKey(tier: ModelSlot): Promise<boolean> {
    this.busy = true
    try {
      const view = await this.#send<ModelSettingsView>(adminOps.clearModelKey(tier))
      if (!view) return false
      this.models = view
      return true
    } finally {
      this.busy = false
    }
  }
}

export const admin = new AdminState()
