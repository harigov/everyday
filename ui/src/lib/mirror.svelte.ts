// Settings → Files → "A copy on this computer": the state of the mirror.
//
// The engine is the shell's; this only asks for its status, saves the
// settings and presses its buttons. The status is read again every three
// seconds while the panel is open and the window is shown, which is also
// what makes a pass in progress move.
//
// # Not offered by an old server
//
// A server that predates the mirror answers its index command with
// `unknown_command`; the panel then says the server is too old rather than
// drawing a failure.

import { api } from './api'
import { codeOf } from './admin'
import { errorMessage } from './errors'
import { tooOld } from './mirror'
import type { MirrorSettings, MirrorStatus } from './mirror'

/** How often the status is read while the panel is open. */
export const MIRROR_POLL_MS = 3_000

/** Error codes that mean "the folder has files in it; say yes to uploading them". */
// `confirm_required` is what the shell's `mirror_save_settings` refuses with.
const ADOPT_CODES = new Set(['confirm_required'])

class MirrorState {
  status = $state<MirrorStatus | null>(null)
  error = $state<string | null>(null)
  /** The server or this build cannot keep a copy. */
  tooOld = $state(false)
  busy = $state(false)
  /** A folder with files in it was chosen, and the person must agree to upload them. */
  adopting = $state<{ settings: MirrorSettings; message: string } | null>(null)

  #watching = 0
  #timer: ReturnType<typeof setInterval> | null = null

  get polling(): boolean {
    return this.#timer !== null
  }

  reset(): void {
    this.status = null
    this.error = null
    this.tooOld = false
    this.adopting = null
  }

  async load(): Promise<void> {
    try {
      this.status = await api.mirrorStatus()
      this.error = null
      this.tooOld = false
    } catch (e) {
      this.#fail(e)
    }
  }

  #fail(e: unknown): void {
    if (tooOld(codeOf(e))) this.tooOld = true
    else this.error = errorMessage(e)
  }

  /** The panel opened: read now and every three seconds, until the last one closes. */
  watch(): () => void {
    this.#watching += 1
    if (this.#watching === 1) {
      void this.load()
      this.#timer = setInterval(() => void this.tick(), MIRROR_POLL_MS)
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

  async tick(): Promise<void> {
    if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return
    await this.load()
  }

  /**
   * Save the settings. A folder that already holds files is not adopted on
   * the first try: the shell says so and `adopting` asks the person, who then
   * calls `confirmAdopt`.
   */
  async save(settings: MirrorSettings, adoptExisting = false): Promise<boolean> {
    this.busy = true
    this.error = null
    try {
      this.status = await api.mirrorSaveSettings(settings, adoptExisting)
      this.adopting = null
      return true
    } catch (e) {
      if (ADOPT_CODES.has(codeOf(e))) {
        this.adopting = { settings, message: errorMessage(e) }
      } else {
        this.#fail(e)
      }
      return false
    } finally {
      this.busy = false
    }
  }

  /** Yes, upload what is already in that folder. */
  async confirmAdopt(): Promise<boolean> {
    const pending = this.adopting
    if (!pending) return false
    return this.save(pending.settings, true)
  }

  cancelAdopt(): void {
    this.adopting = null
  }

  /** Change part of the settings and save it, from what is there now. */
  async change(patch: Partial<MirrorSettings>): Promise<boolean> {
    if (!this.status) return false
    return this.save({ ...$state.snapshot(this.status.settings), ...patch })
  }

  /** Ask where the copy should live; the answer, or null if cancelled. */
  async pickRoot(): Promise<string | null> {
    try {
      return await api.mirrorPickRoot()
    } catch (e) {
      this.#fail(e)
      return null
    }
  }

  async syncNow(): Promise<void> {
    await this.#press(() => api.mirrorSyncNow())
  }

  async confirmHeldBack(): Promise<void> {
    await this.#press(() => api.mirrorConfirmHeldBack())
  }

  async reveal(): Promise<void> {
    try {
      await api.mirrorReveal()
    } catch (e) {
      this.#fail(e)
    }
  }

  async #press(action: () => Promise<void>): Promise<void> {
    this.busy = true
    try {
      await action()
      await this.load()
    } catch (e) {
      this.#fail(e)
    } finally {
      this.busy = false
    }
  }
}

export const mirror = new MirrorState()
