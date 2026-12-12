// The phone's app lock, as the interface sees it: whether the page is covered
// and, if the shell says it must be, asking the person to open it.
//
// Only the phone app has one (`mobileShell`); anywhere else every property
// here is false or empty, nothing is listened to and nothing is asked. The
// shell decides whether the app is locked, not this page: the page is
// suspended while the app is away, so its own clock cannot be trusted to be
// in time (`docs/plans/app-lock.md`). What the page does is cover itself
// before anybody has decided anything and take the cover off once the shell
// says so.
//
// So the cover is up for either of two reasons, and down only when there is
// neither (`covered`):
//
// - the page waits to be told (`#waiting`). From the moment it is hidden, at
//   once -- the app switcher takes its picture then, and the returning page
//   must not show what was there before the answer arrives -- until the
//   shell has answered for the visit the page is on (`#visit`);
// - the shell said it is locked, in the newest view there is (`view.seq`).
//
// `state.svelte.ts` is told when the cover comes down (`onUncovered`) so that
// its idle clock starts again; this module imports the api and nothing of
// the app's state, so that can be.

import { api, mobileShell } from './api'
import { errorMessage } from './errors'
import type { AppLockMethod, AppLockView } from './types'

/** What the phone asks with, as it reads in a sentence: "Face ID". */
export function methodName(method: AppLockMethod | null | undefined): string {
  switch (method) {
    case 'faceId':
      return 'Face ID'
    case 'touchId':
      return 'Touch ID'
    case 'opticId':
      return 'Optic ID'
    case 'biometrics':
      return 'your fingerprint or face'
    default:
      return 'your passcode'
  }
}

class AppLock {
  /** What the shell said last; null until it was asked, and always off a phone. */
  view = $state<AppLockView | null>(null)
  /** The system's prompt is up. */
  asking = $state(false)
  /** The last thing that went wrong, in a sentence; cleared by the next try. */
  error = $state('')
  /** A save is under way: the settings control waits. */
  busy = $state(false)

  /** The shell has yet to say whether the app is locked, for the visit the
   *  page is on. True from the start on a phone, never anywhere else. */
  #waiting = $state(mobileShell)

  /** The cover is up. */
  get covered(): boolean {
    return this.#waiting || this.locked
  }
  /** Turned on. */
  get on(): boolean {
    return this.view?.on ?? false
  }
  /** The shell says the person has to prove who they are. */
  get locked(): boolean {
    return this.view?.locked ?? false
  }
  /** The cover is up on something that failed, not on a lock: what it needs
   *  is another try. */
  get stuck(): boolean {
    return this.covered && !this.locked && this.error !== ''
  }

  /** The visits to the page, counted: every time it goes away and every
   *  time it comes back is a new one. An answer for an older one is stale. */
  #visit = 0
  /** A prompt was up as the page went away. */
  #prompted = false
  #listening = false
  #hooks: (() => void)[] = []
  /** The ask under way, so a second never starts beside it. */
  #pending: Promise<void> | null = null
  /** The asks, counted. */
  #asks = 0
  /** What the button does when something failed. */
  #retry: () => Promise<void> = () => Promise.resolve()

  /** Called once, before the app is drawn. On a phone the cover is up from
   *  now until the shell has answered. */
  start(): void {
    if (!mobileShell || this.#listening || typeof document === 'undefined') return
    this.#listening = true
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') this.#away()
      else void this.#look()
    })
    void this.#look()
  }

  /** Be told whenever the cover has come down: the person is back, whether
   *  they were asked who they are or not. Registered once each. */
  onUncovered(fn: () => void): void {
    this.#hooks.push(fn)
  }

  /** Ask the person, with the system's prompt. Only the button does this
   *  after the one that comes by itself on each return; never two at once. */
  async unlock(): Promise<void> {
    if (!mobileShell) return
    this.#pending ??= this.#ask()
    return this.#pending
  }

  /** Cover the app and have the shell lock it (More → Lock, the idle timer). */
  async lock(): Promise<void> {
    if (!mobileShell || !this.on) return
    const visit = this.#begin(() => this.lock())
    this.#waiting = true
    try {
      this.#apply(await api.appLockNow())
    } catch (e) {
      if (visit === this.#visit) this.error = errorMessage(e)
      return
    }
    if (visit === this.#visit) this.#answered()
  }

  /** Save the setting. The shell asks the person first when `on` changes,
   *  and answers what is true afterwards, which may be what it was. */
  async set(on: boolean, afterSeconds: number): Promise<void> {
    if (!mobileShell) return
    this.busy = true
    this.error = ''
    try {
      this.#apply(await api.appLockSet(on, afterSeconds))
    } catch (e) {
      this.error = errorMessage(e)
      // What is true now, and not only what went wrong: the phone's passcode
      // may have been taken off since the page last heard.
      await api.appLockStatus().then(
        (view) => this.#apply(view),
        () => {},
      )
    } finally {
      this.busy = false
    }
  }

  /** Try again what failed: the button under the cover's error. */
  tryAgain(): Promise<void> {
    return this.#retry()
  }

  /** The page is going away: covered before anything else is known. */
  #away(): void {
    this.#visit++
    this.#prompted = this.asking
    if (this.on || this.view === null) this.#waiting = true
  }

  /** The page is there to be looked at, for the first time or again: the
   *  shell says whether it is locked, and if it is, the person is asked. The
   *  first time is no different: the system may have thrown the page away in
   *  the background and started it over. */
  async #look(): Promise<void> {
    const visit = this.#begin(() => this.#look())
    // Not by itself if a prompt was up as the page went away. An older
    // Android asks for the passcode on a screen of its own, over the app:
    // saying no there brings the page back, and it would only ask again.
    const prompted = this.#prompted
    this.#prompted = false
    try {
      this.#apply(await api.appLockReturned())
    } catch (e) {
      if (visit === this.#visit) this.error = errorMessage(e)
      return
    }
    if (visit !== this.#visit) return
    this.#answered()
    if (!this.locked) return
    if (!prompted) return this.unlock()
    // Its answer may be on its way, and opens the app when it comes. Should
    // it never, the button is there to ask again.
    this.#pending = null
    this.asking = false
  }

  /** A new visit, with nothing wrong yet. `retry` is what to do again if it
   *  fails. Answers the visit's number. */
  #begin(retry: () => Promise<void>): number {
    this.error = ''
    this.#retry = retry
    return ++this.#visit
  }

  async #ask(): Promise<void> {
    const ask = ++this.#asks
    this.asking = true
    this.error = ''
    try {
      this.#apply(await api.appLockUnlock())
    } catch (e) {
      if (ask === this.#asks) this.error = errorMessage(e)
    } finally {
      // Not if this one was given up on and another is up.
      if (ask === this.#asks) {
        this.#pending = null
        this.asking = false
      }
    }
  }

  /** Keep what the shell said, unless it has said something newer. */
  #apply(view: AppLockView): void {
    if (this.view && view.seq < this.view.seq) return
    const was = this.covered
    this.view = view
    this.#tell(was)
  }

  /** The shell has answered for the visit the page is on. */
  #answered(): void {
    const was = this.covered
    this.#waiting = false
    this.#tell(was)
  }

  /** The hooks, if the cover was up and is not any more. */
  #tell(was: boolean): void {
    if (was && !this.covered) for (const fn of this.#hooks) fn()
  }
}

export const appLock = new AppLock()

/**
 * Stop the app's shortcuts while the cover is up. Installed once from `main.ts`
 * before the app is drawn, on `window` in the capture phase, so it runs ahead
 * of every listener the app adds after it: the cover is a layer over the
 * app, and a key must not reach what is under it. The cover's own button
 * still works: Enter and Space on it are left to the browser.
 */
export function guardKeys(cover: () => Element | null): void {
  if (!mobileShell || typeof window === 'undefined') return
  window.addEventListener(
    'keydown',
    (e) => {
      if (!appLock.covered) return
      e.stopImmediatePropagation()
      const inside = e.target instanceof Node && !!cover()?.contains(e.target)
      if (!inside) e.preventDefault()
    },
    true,
  )
}
