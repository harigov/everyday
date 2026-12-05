// The notification service.
//
// One call, from anywhere:
//
//     import { notify } from './lib/notify.svelte'
//
//     notify.success('Calendar refreshed')
//     notify.error('Your journal could not be saved', {
//       body: 'The last few minutes of writing are still in the editor.',
//       reach: 'user',
//     })
//
// The caller says what happened and how far it needs to reach. It does not
// say *where* the message is drawn, because that answer changes with things
// no call site can know -- whether the window is in front of the user, and
// whether this machine will let the app post to the notification centre.
// `notify-policy.ts` makes that decision in one place, and this file carries
// it out.
//
// # Every platform this app runs on
//
// The application is a Tauri shell around a webview, so there are three
// worlds it can find itself in, and each gets the best channel it has:
//
//   * the packaged app on macOS, Linux and Windows -- and iOS and Android
//     when those shells exist -- posts through the shell's
//     `post_notification`, to the platform's own notification centre, and
//     asks `tauri-plugin-notification` whether it may. Nothing here is
//     conditioned on the operating system: the shell is the portability
//     layer, and adding a mobile target adds no code in this file.
//   * the interface running in a plain browser on its mock backend
//     (`make ui`) posts through the web Notification API, so the routing
//     above can actually be exercised while the interface is being designed.
//   * anywhere the answer is no -- permission refused, an old webview, a
//     Linux session with no notification daemon -- the toast stack is the
//     whole service, and every notification still arrives. Degrading is the
//     normal case, not the error case.

import { api, hasShell, onShellNotification } from './api'
import { showWebNotification } from './web'
import { channelFor, push, toToast, type NotifySpec, type Toast } from './notify-policy'
import { hearWheelWhen } from './wheel'

export type { NotifyLevel, NotifyReach, NotifySpec, Toast } from './notify-policy'

/**
 * A way to reach the operating system's own notifications.
 *
 * Both implementations below are lazy about permission on purpose. Asking at
 * startup produces a system prompt over a window the user has not looked at
 * yet, for a capability they have not yet been given a reason to want, and
 * the reflex answer to that prompt is "no" -- which is a decision that
 * sticks. The ask happens the first time something genuinely needs to reach
 * a person who is not looking.
 */
interface OsChannel {
  /** Permission, requested once and remembered. False if it cannot be had. */
  ready(): Promise<boolean>
  send(toast: Toast): void | Promise<void>
}

const NO_OS: OsChannel = {
  ready: () => Promise.resolve(false),
  send: () => {},
}

async function tauriChannel(): Promise<OsChannel> {
  const plugin = await import('@tauri-apps/plugin-notification')
  let granted: boolean | null = null
  return {
    async ready() {
      if (granted !== null) return granted
      granted = await plugin.isPermissionGranted()
      if (!granted) granted = (await plugin.requestPermission()) === 'granted'
      return granted
    },
    // Not the plugin's `sendNotification`, which on Linux reports success
    // and delivers nothing: see `crates/jatayu-app/src/notice.rs`. The
    // shell answers once the desktop has, so a rejection is what lets the
    // caller put up a toast on a session with no notification service.
    send: (toast) => api.postNotification(toast.title, toast.body, toast.key),
  }
}

function webChannel(): OsChannel {
  if (!('Notification' in window)) return NO_OS
  let granted: boolean | null = null
  return {
    async ready() {
      if (granted !== null) return granted
      if (Notification.permission === 'denied') return (granted = false)
      granted =
        Notification.permission === 'granted' ||
        (await Notification.requestPermission()) === 'granted'
      return granted
    },
    // Through the service worker where there is one -- Android's Chrome and
    // an iPhone's home-screen app have no other way -- and tagged with the
    // key, so a push about the same thing is the same notification.
    send(toast) {
      void showWebNotification(toast.title, toast.body ?? '', toast.key ?? '')
    },
  }
}

// Resolved once, at module load, and awaited at the point of use. The import
// is eager because a dynamic import in the middle of handling a failed save
// is a network round trip in development and a chunk load in production --
// either can fail, and the notification that a save is failing is the last
// one that should be lost to a loading error.
const osChannel: Promise<OsChannel> = hasShell
  ? tauriChannel().catch(() => NO_OS)
  : Promise.resolve(webChannel())

/** Options a caller may add to the level shorthands. */
type Options = Omit<NotifySpec, 'title' | 'level'>

class Notifications {
  /** What the toast stack is showing, oldest first. */
  toasts = $state<Toast[]>([])

  #nextId = 1
  #timers = new Map<number, ReturnType<typeof setTimeout>>()
  #listening = false

  /**
   * Raise a notification. The general form; most call sites want one of the
   * four shorthands below.
   *
   * Returns the toast's id, which `dismiss` takes -- worth keeping for a
   * notification that describes an ongoing condition the caller will later
   * find to be over. Zero when the notification went to the operating system
   * and nowhere else, since there is nothing on screen to dismiss.
   *
   * Deliberately not `async`. This is called from `catch` blocks and from
   * reactive code all over the interface, and a notification service that
   * makes its callers think about awaiting it -- or that produces an
   * unhandled rejection when they do not -- will not get used.
   */
  post(spec: NotifySpec): number {
    // Routing has to be synchronous -- `post` is called from `catch` blocks
    // all over the interface and cannot be made awaitable -- but permission
    // is not knowable without asking, and asking is deliberately deferred to
    // the first notification that needs it. So this routes *optimistically*:
    // `osUsable` means "worth trying", not "granted". Delivery reports back
    // whether it actually happened, and a message that did not get out falls
    // back to a toast below. Nothing is lost to an unanswered prompt.
    const channel = channelFor(spec, { focused: somebodyAtWindow(), osReady: osUsable })

    if (channel === 'toast') return this.#show(spec)

    if (channel === 'both') {
      // The toast is the thing itself here, so it goes up regardless of what
      // the operating system does with its copy.
      const id = this.#show(spec)
      void deliverToOs(spec)
      return id
    }

    // Bound for the notification centre and nowhere else. A keyed
    // notification still supersedes whatever is on screen under that key:
    // the key means "this is the current state of this condition", and
    // leaving the previous state up would contradict the message just sent.
    // Without this, the toast saying a journal cannot be saved outlived the
    // notification saying it could again.
    this.#dismissKey(spec.key)
    void deliverToOs(spec).then((delivered) => {
      if (!delivered) this.#show(spec)
    })
    return 0
  }

  /** Put a notification on screen, and arm its dwell timer. */
  #show(spec: NotifySpec): number {
    const toast = toToast(spec, this.#nextId++)
    // A keyed toast replaces one that may have a dwell timer running against
    // its old id. Clearing every timer that is no longer on screen is the
    // only way to be sure of that without tracking the replacement by hand.
    this.toasts = push(this.toasts, toast)
    this.#sweepTimers()
    if (toast.timeout !== null) {
      this.#timers.set(
        toast.id,
        setTimeout(() => this.dismiss(toast.id), toast.timeout),
      )
    }
    return toast.id
  }

  /** Take down whatever is on screen under `key`, if anything is. */
  #dismissKey(key: string | undefined) {
    if (key === undefined) return
    const existing = this.toasts.find((t) => t.key === key)
    if (existing) this.dismiss(existing.id)
  }

  info(title: string, opts: Options = {}): number {
    return this.post({ ...opts, title, level: 'info' })
  }

  success(title: string, opts: Options = {}): number {
    return this.post({ ...opts, title, level: 'success' })
  }

  warn(title: string, opts: Options = {}): number {
    return this.post({ ...opts, title, level: 'warning' })
  }

  error(title: string, opts: Options = {}): number {
    return this.post({ ...opts, title, level: 'error' })
  }

  /**
   * Cancel the dwell timers of toasts that are no longer on screen.
   *
   * A keyed toast replaces its predecessor rather than dismissing it, so the
   * predecessor's timer would otherwise still be pending -- and would fire
   * `dismiss` on an id that no longer exists. Harmless today, and exactly the
   * kind of leak that stops being harmless once toasts carry anything heavier
   * than a string.
   */
  #sweepTimers() {
    const live = new Set(this.toasts.map((t) => t.id))
    for (const [id, timer] of this.#timers) {
      if (live.has(id)) continue
      clearTimeout(timer)
      this.#timers.delete(id)
    }
  }

  /** Take one toast off the screen. Safe to call for an id already gone. */
  dismiss(id: number) {
    const timer = this.#timers.get(id)
    if (timer) clearTimeout(timer)
    this.#timers.delete(id)
    this.toasts = this.toasts.filter((t) => t.id !== id)
  }

  /**
   * Take everything off the screen.
   *
   * Called when the vault locks: a toast can be quoting an entry title or a
   * project name, and those are decrypted contents of the vault. They must
   * go when the key does, for the same reason the search index does.
   */
  clear() {
    for (const timer of this.#timers.values()) clearTimeout(timer)
    this.#timers.clear()
    this.toasts = []
  }

  /** Run a toast's action, then take it off the screen. */
  act(toast: Toast) {
    toast.action?.run()
    this.dismiss(toast.id)
  }

  /**
   * Start relaying notifications raised by the Rust shell.
   *
   * The shell does background work the interface never sees -- refreshing a
   * subscribed calendar on a timer, most of all -- and before this there was
   * no way for it to say anything about it except a log line. It emits, this
   * consumes, and the routing above applies to a notification from the shell
   * exactly as it does to one from a component. That is the point of having
   * one service rather than two: the rule about not putting a banner over a
   * focused window is written once.
   */
  listenToShell() {
    if (this.#listening) return
    this.#listening = true
    onShellNotification((n) =>
      this.post({
        title: n.title,
        // `Option<String>` crosses the bridge as null; the spec's absent
        // field is `undefined`. Normalising here keeps every other call site
        // free of a distinction that only exists because of serde.
        body: n.body ?? undefined,
        level: n.level,
        reach: n.reach,
        key: n.key ?? undefined,
      }),
    )
  }
}

/** Is the window in front of the user? */
export function windowInFront(): boolean {
  return document.visibilityState === 'visible' && document.hasFocus()
}

/**
 * How long without a key, a click, a scroll or the pointer moving before a
 * window in front stops counting as watched.
 */
const AWAY_AFTER_MS = 2 * 60 * 1000

/** When this window last saw somebody use it. */
let lastInput = Date.now()
// Guarded on the method rather than on `window`: the store tests stand in a
// bare object for it.
if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
  for (const type of ['keydown', 'pointerdown', 'pointermove'] as const) {
    window.addEventListener(type, () => (lastInput = Date.now()), { capture: true, passive: true })
  }
  // The wheel only once a minute has gone by with nothing else: listening
  // for it at all makes the webview wait for this page's script before it
  // scrolls anything. See `lib/wheel.ts`.
  hearWheelWhen(
    () => Date.now() - lastInput >= AWAY_AFTER_MS / 2,
    () => (lastInput = Date.now()),
  )
}

/**
 * Is somebody looking at this window: in front, *and* used in the last two
 * minutes or with the pointer or the focus in one of its frames?
 *
 * What decides between a toast and the notification centre. In front alone
 * is not enough: a window left focused when its person walked away, or took
 * a call on their phone, stays focused, and "Design sync starts in 10
 * minutes" became a toast that sat in an empty room for five seconds. Only
 * here, not in `windowInFront`: mail marks a thread read when the window is
 * in front, and it is asked again when the window comes back, not when the
 * pointer moves.
 */
function somebodyAtWindow(): boolean {
  return windowInFront() && (Date.now() - lastInput < AWAY_AFTER_MS || inAFrame())
}

/**
 * Is the pointer over, or the focus inside, one of the window's frames -- a
 * message's body, an attachment's viewer? Keys, scrolling and the pointer in
 * a frame never reach this document, so somebody reading a long message
 * would otherwise count as away after two minutes; the frame element itself
 * still shows as hovered, or as the focused one, out here.
 */
function inAFrame(): boolean {
  return (
    document.activeElement?.tagName === 'IFRAME' || document.querySelector('iframe:hover') !== null
  )
}

/**
 * Whether the OS channel is worth trying, for the synchronous routing
 * decision in `post`.
 *
 * Optimistic on purpose. It cannot start as "granted", because finding that
 * out means asking and asking is deferred until something needs it -- and a
 * flag that only becomes true inside the delivery path is a flag routing can
 * never switch on, which is a notification service that never notifies. So
 * it starts true, the first `reach: 'user'` notification triggers the ask,
 * and this goes false and stays false the moment the answer is no.
 * Everything routes to toasts from then on, which is exactly what a refused
 * permission should mean.
 */
let osUsable = true

/** Deliver to the notification centre. False if it did not get out. */
async function deliverToOs(spec: NotifySpec): Promise<boolean> {
  let channel: OsChannel
  try {
    channel = await osChannel
    if (!(await channel.ready())) {
      osUsable = false
      return false
    }
  } catch {
    // A notification that cannot be delivered is not worth raising an error
    // about a notification. The caller puts up a toast on a false, so
    // failing quietly here loses nothing.
    osUsable = false
    return false
  }
  try {
    await channel.send(toToast(spec, 0))
    return true
  } catch {
    // The desktop would not take this one. That is no answer about the next:
    // a notification daemon can be restarting, so this one becomes a toast
    // and the next one is tried.
    return false
  }
}

/**
 * The service. One instance, imported anywhere:
 *
 *     import { notify } from '../lib/notify.svelte'
 */
export const notify = new Notifications()
