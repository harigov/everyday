// The phone's own half, as the interface sees it: whether this phone sends
// its app usage to Screen time, enforces Screen time's limits, and sends its
// health data to Health -- and what each still needs from the system.
//
// Only the phone app has any of it (`mobileShell`); everywhere else `status`
// stays null and nothing is asked. The phone shell answers every call itself
// (`phone_*`, `crates/jatayu-app/src/phone`) with the whole status as it is
// afterwards, so this keeps one value and replaces it wholesale.
//
// The shell syncs on its own every ten minutes while the app runs. Coming
// back to the front is the moment somebody is likely to look, so the app
// asks for a sync then too: the listener below, installed once, on a phone.
// See docs/plans/phone.md.
//
// What a sync sent is the phone's own doing, and the vault's word that it
// arrived may never reach this window: it is taken as the window's own
// change. So a store that shows what the phone sends -- Screen time, Health
// -- asks to be told here instead (`afterSync`).

import { api, mobileShell } from './api'
import { errorMessage } from './errors'
import type { PhoneFeatureName, PhonePermission, PhoneStatus } from './types'

/** How long after coming back to the front a sync is asked for: a quick
 *  look away and back (a notification, the app switcher) is not worth one. */
const RESUME_AFTER_MS = 30_000

class PhoneSync {
  /** What the phone shell said last; null before it was asked, and always
   *  on anything but the phone app. */
  status = $state<PhoneStatus | null>(null)
  /** A call is under way: buttons wait. Counted, not set and cleared: the
   *  page, Health's sources, a return to the front and a saved limit may
   *  each have one going at once, and the first to answer must not bring
   *  the buttons back while another is still out. */
  busy = $state(false)
  /** A sync is under way, the one call worth saying so for ("Syncing…"):
   *  it may take a while, the others answer at once or once the person is
   *  back from the system's page. Counted for the same reason. */
  syncing = $state(false)
  /** The last call's failure, in a sentence; cleared by the next success. */
  error = $state('')

  /** Whether there is a phone half to show at all. */
  get here(): boolean {
    return mobileShell
  }

  private hiddenAt = 0
  private listening = false
  /** Calls out now, and of those, syncs: what `busy` and `syncing` say. */
  private calls = 0
  private syncs = 0
  private after: (() => void)[] = []

  /** Ask the shell where things stand. Quiet on failure, but kept in `error`. */
  async load(): Promise<void> {
    if (!mobileShell) return
    this.listen()
    await this.run(() => api.phoneStatus())
  }

  /** Turn one of the three on or off. Turning on asks the system for what it
   *  needs first; the answer is what is true once the person is back. */
  enable(feature: PhoneFeatureName, on: boolean): Promise<void> {
    return this.run(() => api.phoneEnable(feature, on))
  }

  /** Send the person to what is missing: the system's dialog or page. */
  permission(kind: PhonePermission): Promise<void> {
    return this.run(() => api.phonePermission(kind))
  }

  /** Send what is new now. Asked again while one is under way -- a limit
   *  saved while the app's return to the front is still syncing -- it is
   *  asked of the shell all the same: the one under way may have read the
   *  limits before the save, and the shell itself waits for a sync that
   *  began after the asking rather than running two side by side
   *  (`phone/sync.rs`). Dropping the second here would leave the guard on
   *  the old limits until the next timed sync, ten minutes off. */
  async sync(): Promise<void> {
    if (!mobileShell) return
    this.syncs++
    this.syncing = true
    try {
      await this.run(() => api.phoneSync())
    } finally {
      this.syncs--
      this.syncing = this.syncs > 0
    }
    if (!this.error) for (const fn of this.after) fn()
  }

  /** Be told whenever a sync has gone through: what the phone had is in
   *  the vault now. For the stores that show it; registered once each. */
  afterSync(fn: () => void): void {
    this.after.push(fn)
  }

  /** iPhone: choose which apps a limit covers there. */
  pickApps(limitId: string, name: string): Promise<void> {
    return this.run(() => api.phonePickApps(limitId, name))
  }

  /** The name this phone's usage is filed under in Screen time. */
  setDevice(device: string): Promise<void> {
    return this.run(() => api.phoneSetDevice(device))
  }

  private async run(call: () => Promise<PhoneStatus>): Promise<void> {
    if (!mobileShell) return
    this.calls++
    this.busy = true
    try {
      this.status = await call()
      this.error = ''
    } catch (e) {
      this.error = errorMessage(e)
    } finally {
      this.calls--
      this.busy = this.calls > 0
    }
  }

  /** Sync when the app comes back to the front after a while away. */
  private listen(): void {
    if (this.listening || typeof document === 'undefined') return
    this.listening = true
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') {
        this.hiddenAt = Date.now()
      } else if (this.hiddenAt && Date.now() - this.hiddenAt >= RESUME_AFTER_MS) {
        this.hiddenAt = 0
        void this.sync()
      }
    })
  }
}

export const phoneSync = new PhoneSync()
