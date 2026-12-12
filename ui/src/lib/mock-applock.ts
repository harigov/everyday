// The phone shell's app lock, as the mock plays it: `app_lock_*`.
//
// Only a phone has these (`?mobile` in the mock). It is off to begin with,
// as on a phone that never turned it on; `?applock` starts it on and locked,
// as a phone finds the app after a restart. The mock plays an Android phone,
// or an iPhone with `?ios`, which asks with Face ID there.
//
// The person is asked at once and says yes, as somebody looking at the phone
// would. With `?applockdenied` every ask comes back cancelled instead, so the
// cover stays up with its button; with `?nopasscode` the phone has nothing to
// ask with, and says so as the shell does. See docs/plans/app-lock.md.
//
// Nothing here has a clock. The shell knows how long the app was away, on a
// clock that keeps counting while the phone sleeps; the mock is told by a
// test (`mockAppLockAway`) and otherwise the app is never away for long, so a
// page that is hidden and shown again finds the app as it left it.

import type { AppLockMethod, AppLockView } from './types'
import { VaultError } from './types'

/** The shell's `app_lock_*` commands: this phone's, answered locked or not. */
export const MOCK_APP_LOCK_SHELL_COMMANDS: ReadonlySet<string> = new Set([
  'app_lock_status',
  'app_lock_unlock',
  'app_lock_returned',
  'app_lock_now',
  'app_lock_set',
])

function flag(name: string): boolean {
  return typeof location !== 'undefined' && new URLSearchParams(location.search).has(name)
}

/** The same sentence the shell gives for a phone with no passcode. */
const NO_PASSCODE = 'Set a passcode on this iPhone first'

function method(): AppLockMethod | null {
  if (flag('nopasscode')) return null
  return flag('ios') ? 'faceId' : 'biometrics'
}

let on = flag('applock')
let locked = flag('applock')
let afterSeconds = 60
/** How many views have been given out, as the shell counts them. */
let views = 0
/** How long the app was away, as a test has said; null if it was not. */
let away: number | null = null

/** For a test: the app was away for this many seconds, and is back now. The
 *  next `app_lock_returned` takes it, as the shell forgets it once asked. */
export function mockAppLockAway(seconds: number): void {
  away = seconds
}

/** For a test: back to how a phone that never used it starts. */
export function mockAppLockReset(): void {
  on = flag('applock')
  locked = on
  afterSeconds = 60
  away = null
}

function view(): AppLockView {
  const how = method()
  return {
    seq: ++views,
    on,
    afterSeconds,
    locked: on && locked,
    method: how,
    reason: how ? null : NO_PASSCODE,
  }
}

/** Whether the person said yes to the system's prompt. */
function asked(): boolean {
  return !flag('applockdenied')
}

function cannotAsk(): never {
  throw new VaultError('unsupported', NO_PASSCODE)
}

export function mockAppLock(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'app_lock_status':
      return view()
    case 'app_lock_unlock':
      if (!on || !locked) return view()
      if (method() === null) return cannotAsk()
      if (asked()) locked = false
      return view()
    case 'app_lock_returned': {
      const gone = away
      away = null
      if (on && gone !== null && gone >= afterSeconds) locked = true
      return view()
    }
    case 'app_lock_now':
      if (on) locked = true
      return view()
    case 'app_lock_set': {
      const next = args.on === true
      const seconds = typeof args.afterSeconds === 'number' ? args.afterSeconds : afterSeconds
      if (next !== on) {
        // Turning it on or off asks first, so a lock the phone cannot open is
        // never turned on and a borrowed phone cannot quietly lose it.
        if (method() === null) return cannotAsk()
        if (!asked()) return view()
        on = next
        locked = false
      }
      afterSeconds = seconds
      return view()
    }
  }
  throw new VaultError('unsupported', `The mock phone has no ${cmd}.`)
}
