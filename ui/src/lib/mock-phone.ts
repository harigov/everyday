// The phone shell's own half, as the mock plays it: `phone_*`.
//
// Only a phone has these (`?mobile` in the mock); a desktop's interface never
// sends them. The mock plays an Android phone, or an iPhone with `?ios`, that
// has been allowed nothing yet: turning a feature on asks for what it needs,
// which the mock then grants at once, as a person tapping "Allow" would. With
// `?phonedenied` the person comes back from each of those questions having
// allowed nothing, so what is still missing stays on the settings page, each
// with its button -- and a press of one of those buttons is allowed, as a
// person sent to the right page would. See docs/plans/phone.md.
//
// The guard counts the limits it would keep from the screen-time mock's own
// (`mockLimits`): on Android those that name an app, on an iPhone those with
// apps chosen there. On Android it lists battery among what it lacks until
// that is allowed too, as the phone does -- a suggestion the guard runs
// without, never asked for when the guard is turned on.
//
// The phone's Health source is the computer's, which the health mock holds
// (`mock-health.ts`, which tells this file how to reach it with
// `mockPhoneComputer`, so neither imports the other's state): turning Health
// off pauses it there, turning it on resumes it, and a sync finds it paused
// and sends nothing, as the shell does. With `?nohealth` the phone has no
// health store to read, and says so in Health's own note.

import { mockLimits } from './mock-screentime'
import type {
  PhoneFeature,
  PhoneFeatureName,
  PhonePermission,
  PhoneStatus,
  SiteLimit,
} from './types'
import { VaultError } from './types'

/** The shell's `phone_*` commands: this phone's, answered locked or not. */
export const MOCK_PHONE_SHELL_COMMANDS: ReadonlySet<string> = new Set([
  'phone_status',
  'phone_enable',
  'phone_permission',
  'phone_sync',
  'phone_pick_apps',
  'phone_set_device',
])

/** Now, by the page's clock -- which the phone check stops at one moment, so
 *  "last synced" reads the same on every run. */
function now(): string {
  return new Date().toISOString()
}

function flag(name: string): boolean {
  return typeof location !== 'undefined' && new URLSearchParams(location.search).has(name)
}

function ios(): boolean {
  return flag('ios')
}

/** The person says no to every question the system asks. */
function denies(): boolean {
  return flag('phonedenied')
}

/** No health store on this phone: Health Connect missing, or an iPad. */
function noHealth(): boolean {
  return flag('nohealth')
}

/** What the phone says about its health store, when it cannot be read --
 *  Health's own note, as Health Connect puts it (`Health.note`). An iPad
 *  says nothing. */
function healthNote(): string | undefined {
  return noHealth() && !ios() ? 'Health Connect is not available on this phone' : undefined
}

/** The shell's sentence for a sync that found the source paused on the
 *  computer (`phone/sync.rs`). */
const HEALTH_PAUSED = 'Paused on the computer: resume it in Health → Sources to send again'

/** The computer's half of this phone's Health source: whether it is paused
 *  there, and pausing or resuming it, as the shell asks the vault. */
export interface PhoneComputer {
  paused(sourceId: string): boolean
  setPaused(sourceId: string, paused: boolean): void
}

/** Until the health mock says how, no source is ever paused. */
let computer: PhoneComputer = { paused: () => false, setPaused: () => {} }

/** The health mock's way to the source it holds for this phone. */
export function mockPhoneComputer(hooks: PhoneComputer): void {
  computer = hooks
}

const granted = new Set<PhonePermission>()
let device = ''
const enabled = { usage: false, guard: false, health: false }
const last: Record<PhoneFeatureName, string | undefined> = {
  usage: undefined,
  guard: undefined,
  health: undefined,
}
const errors: Record<PhoneFeatureName, string | undefined> = {
  usage: undefined,
  guard: undefined,
  health: undefined,
}
const picked: Record<string, string> = {}
let healthSource: string | undefined

/** What the guard needs on this kind of phone. */
function guardNeeds(): PhonePermission[] {
  return ios() ? ['familyControls'] : ['usageAccess', 'overlay', 'notifications']
}

/** What the guard lists as missing: what it needs, and on Android battery
 *  saving still on for it, which it runs without. */
function guardMissing(): PhonePermission[] {
  const wanted: PhonePermission[] = ios() ? guardNeeds() : [...guardNeeds(), 'battery']
  return wanted.filter((p) => !granted.has(p))
}

function usageNeeds(): PhonePermission[] {
  return ios() ? ['familyControls'] : ['usageAccess']
}

function needsOf(which: PhoneFeatureName): PhonePermission[] {
  if (which === 'health') return ['health']
  return which === 'guard' ? guardNeeds() : usageNeeds()
}

function permitted(which: PhoneFeatureName): boolean {
  return needsOf(which).every((p) => granted.has(p))
}

/** What a sync of one feature leaves behind: when it worked, or why not --
 *  as the shell keeps it in `last` for the settings page. */
function synced(which: PhoneFeatureName): void {
  if (!enabled[which]) return
  if (which === 'health' && healthSource && computer.paused(healthSource)) {
    // Asked before reading anything: a paused source would refuse it.
    errors.health = HEALTH_PAUSED
    return
  }
  if (which === 'guard' || permitted(which)) {
    // The guard is handed its limits whatever it still lacks; it only
    // starts once it has everything (`running`).
    last[which] = now()
    errors[which] = undefined
  } else if (which === 'usage') {
    errors.usage = ios()
      ? 'Screen Time has not allowed Jatayu to read your app usage.'
      : 'Usage access is off for Jatayu.'
  } else {
    errors.health = 'Jatayu has not been allowed to read health data.'
  }
}

function feature(which: PhoneFeatureName): PhoneFeature {
  return {
    enabled: enabled[which],
    available: which !== 'health' || !noHealth(),
    permitted: permitted(which),
    ...(last[which] ? { lastAt: last[which] } : {}),
    ...(errors[which] ? { lastError: errors[which] } : {}),
  }
}

/** Whether the guard keeps `limit` on this phone: on Android one that
 *  names an app, on an iPhone one with apps chosen there. */
function keeps(limit: SiteLimit): boolean {
  if (!limit.enabled) return false
  return ios() ? picked[limit.id] !== undefined : (limit.apps?.length ?? 0) > 0
}

/** How many limits the guard keeps on this phone; none while it is off. */
function guardLimits(): number {
  return enabled.guard ? mockLimits().filter(keeps).length : 0
}

function status(): PhoneStatus {
  const note = healthNote()
  return {
    platform: ios() ? 'ios' : 'android',
    device: device || (ios() ? 'An iPhone' : 'Google Pixel 7'),
    usage: feature('usage'),
    guard: {
      ...feature('guard'),
      missing: guardMissing(),
      running: enabled.guard && permitted('guard'),
      limits: guardLimits(),
      picked: { ...picked },
    },
    health: {
      ...feature('health'),
      ...(healthSource ? { sourceId: healthSource } : {}),
      ...(note ? { note } : {}),
    },
  }
}

function str(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

export function mockPhone(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'phone_status':
      return status()
    case 'phone_enable': {
      const which = str(args.feature)
      if (which !== 'usage' && which !== 'guard' && which !== 'health') {
        throw new VaultError('invalid', `There is no "${which}" on a phone.`)
      }
      const on = args.on === true
      if (on && which === 'health' && noHealth()) {
        const why = healthNote() ?? 'Health data is not available on this device'
        throw new VaultError('unsupported', why)
      }
      enabled[which] = on
      if (on) {
        if (!denies()) for (const p of needsOf(which)) granted.add(p)
        if (which === 'health') {
          // Connecting finds the source this phone had, and resumes it.
          healthSource ??= ios() ? 'hsrc-phone-ios' : 'hsrc-phone-android'
          computer.setPaused(healthSource, false)
        }
        synced(which)
      } else if (which === 'health') {
        // Stopped here: paused on the computer too, so it is not reported
        // as gone quiet, and what the last sync said is no longer news.
        if (healthSource) computer.setPaused(healthSource, true)
        errors.health = undefined
      }
      return status()
    }
    case 'phone_permission':
      granted.add(str(args.kind) as PhonePermission)
      return status()
    case 'phone_sync':
      for (const k of ['usage', 'guard', 'health'] as const) synced(k)
      return status()
    case 'phone_pick_apps': {
      if (!ios()) throw new VaultError('unsupported', 'On Android a limit names its apps itself.')
      const id = str(args.limitId)
      if (id) picked[id] = '3 apps, 1 category'
      return status()
    }
    case 'phone_set_device':
      device = str(args.device).trim().slice(0, 100)
      return status()
  }
  throw new VaultError('unsupported', `The mock phone has no ${cmd}.`)
}
