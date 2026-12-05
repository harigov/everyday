// Notifications on this phone (or browser), from the web app: its service
// worker, its push subscription, and the phones Settings → Notices lists.
//
// The server half is `jatayu_service::push`; `public/sw.js` is the worker
// that shows what arrives. Turning notifications on here is:
//
//   1. the browser's own permission, asked from a tap (iOS refuses to ask
//      otherwise, and a prompt nobody asked for is answered "no");
//   2. a subscription to this browser's push service -- Apple's on an
//      iPhone, Google's for Android's Chrome -- made with the vault's public
//      key (`push_public_key`), so only this vault can send to it;
//   3. that subscription handed to the computer (`add_push_phone`), which
//      keeps it sealed and pushes to it from then on.
//
// An iPhone or iPad takes pushes only in an app added to the Home Screen and
// opened from there; in Safari itself there is no push at all, and the
// panel says how to add it instead.
//
// Only the web app subscribes. The desktop and phone apps have the shell's
// own notifications; they still list the phones, and can remove one or send
// it a test.

import { api, isWeb } from './api'
import { app, errorMessage, quietly } from './state.svelte'
import type { PushPhone } from './types'
import { deviceLabel, keyBytes } from './push-keys'

/** Whether this page can hold a service worker and a push subscription. */
function browserCanPush(): boolean {
  return (
    isWeb &&
    typeof window !== 'undefined' &&
    window.isSecureContext &&
    'serviceWorker' in navigator &&
    'PushManager' in window &&
    'Notification' in window
  )
}

/** An iPhone, an iPad, or an iPad that says it is a Mac. */
function isAppleMobile(): boolean {
  if (typeof navigator === 'undefined') return false
  return (
    /iPhone|iPad|iPod/.test(navigator.userAgent) ||
    (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1)
  )
}

/** Opened from the Home Screen, as an app, rather than in a browser tab. */
function standalone(): boolean {
  if (typeof window === 'undefined') return false
  return (
    window.matchMedia?.('(display-mode: standalone)').matches === true ||
    (navigator as { standalone?: boolean }).standalone === true
  )
}

function sameBytes(a: ArrayBuffer | null | undefined, b: Uint8Array): boolean {
  if (!a) return false
  const left = new Uint8Array(a)
  return left.length === b.length && left.every((v, i) => v === b[i])
}

/** What the server keeps of a subscription. */
function keysOf(subscription: PushSubscription): { p256dh: string; auth: string } | null {
  const json = subscription.toJSON()
  const p256dh = json.keys?.p256dh
  const auth = json.keys?.auth
  return p256dh && auth ? { p256dh, auth } : null
}

class PushStore {
  /** This browser can take notifications from the web app at all. */
  readonly supported = browserCanPush()
  /** An iPhone or iPad not opened from the Home Screen: pushes only work
   *  there, so the panel says how to add it. */
  readonly needsHomeScreen = isWeb && isAppleMobile() && !standalone()
  /** The browser's own answer: 'default' until asked. */
  permission = $state<NotificationPermission>(
    typeof Notification === 'undefined' ? 'denied' : Notification.permission,
  )
  /** This browser's push address, when it has a subscription. */
  endpoint = $state<string | null>(null)
  /** The phones and browsers that get pushes, oldest first. */
  phones = $state<PushPhone[]>([])
  /** Which of them is this browser. */
  thisId = $state<string | null>(null)
  busy = $state(false)
  error = $state<string | null>(null)
  /** A test was sent, to say so beside the button. */
  sent = $state<string | null>(null)

  #registration: Promise<ServiceWorkerRegistration | null> | null = null

  constructor() {
    app.onLock(() => {
      this.phones = []
      this.thisId = null
      this.error = null
      this.sent = null
    })
    // Signed in: the computer gets this browser's address again.
    if (this.supported) {
      $effect.root(() => {
        $effect(() => {
          if (app.screen === 'main') void this.renew()
        })
      })
    }
  }

  /** This browser is among the phones. */
  get on(): boolean {
    return this.thisId !== null
  }

  /**
   * Register the service worker, once, at startup: it is what shows a push,
   * and what a notification's tap comes back through. Then, if this browser
   * already has notifications, hand its subscription over again once
   * signed in -- the computer may have forgotten it (a restore, a phone
   * removed by mistake), and a browser can renew it on its own.
   */
  register(): Promise<ServiceWorkerRegistration | null> {
    if (!this.supported) return Promise.resolve(null)
    this.#registration ??= navigator.serviceWorker
      .register('/sw.js', { scope: '/' })
      .then(async (registration) => {
        const subscription = await registration.pushManager.getSubscription()
        this.endpoint = subscription?.endpoint ?? null
        return registration
      })
      .catch(() => null)
    return this.#registration
  }

  /** The phones, for Settings. */
  async load() {
    try {
      await this.register()
      const answer = await api.listPushPhones(this.endpoint ?? undefined)
      this.phones = answer.phones
      this.thisId = answer.this
      this.error = null
    } catch (e) {
      this.error = errorMessage(e)
      await quietly(e)
    }
  }

  /**
   * Signed in: refresh this browser's keys with the computer, which a
   * browser can renew on its own. Only while the computer still lists it --
   * a phone removed in Settings stays removed, and is turned on again here
   * only by somebody asking.
   */
  async renew() {
    if (!this.supported || this.permission !== 'granted') return
    const registration = await this.register()
    const subscription = await registration?.pushManager.getSubscription()
    const keys = subscription && keysOf(subscription)
    if (!subscription || !keys) return
    try {
      const listed = await api.listPushPhones(subscription.endpoint)
      this.phones = listed.phones
      this.thisId = listed.this
      if (!listed.this) return
      const key = keyBytes(await api.pushPublicKey())
      // Subscribed under another vault's key (a different server, a restore
      // onto a new one): that address is no good for this vault's pushes.
      if (!sameBytes(subscription.options.applicationServerKey, key)) return
      await api.addPushPhone(subscription.endpoint, keys.p256dh, keys.auth, deviceLabel())
    } catch (e) {
      await quietly(e)
    }
  }

  /** Turn notifications on for this browser. From a tap. */
  async enable() {
    if (!this.supported || this.busy) return
    this.busy = true
    this.error = null
    try {
      this.permission = await Notification.requestPermission()
      if (this.permission !== 'granted') {
        this.error =
          this.permission === 'denied'
            ? 'Notifications are blocked for this site. Allow them in the browser’s (or the phone’s) settings, then try again.'
            : 'Notifications were not allowed.'
        return
      }
      const registration = await this.register()
      if (!registration) {
        this.error = 'This browser could not start what shows notifications.'
        return
      }
      const key = keyBytes(await api.pushPublicKey())
      let subscription = await registration.pushManager.getSubscription()
      if (subscription && !sameBytes(subscription.options.applicationServerKey, key)) {
        await subscription.unsubscribe()
        subscription = null
      }
      subscription ??= await registration.pushManager.subscribe({
        userVisibleOnly: true,
        applicationServerKey: key,
      })
      const keys = keysOf(subscription)
      if (!keys) {
        this.error = 'This browser did not give a key to send notifications with.'
        return
      }
      this.endpoint = subscription.endpoint
      await api.addPushPhone(subscription.endpoint, keys.p256dh, keys.auth, deviceLabel())
      await this.load()
    } catch (e) {
      this.error = errorMessage(e)
      await quietly(e)
    } finally {
      this.busy = false
    }
  }

  /** Turn this browser's notifications off: unsubscribe, and say so. */
  async disable() {
    if (this.busy) return
    this.busy = true
    this.error = null
    try {
      const registration = await this.register()
      const subscription = await registration?.pushManager.getSubscription()
      const endpoint = subscription?.endpoint ?? this.endpoint
      if (endpoint) await api.removePushPhone({ endpoint })
      await subscription?.unsubscribe()
      this.endpoint = null
      await this.load()
    } catch (e) {
      this.error = errorMessage(e)
      await quietly(e)
    } finally {
      this.busy = false
    }
  }

  /** Stop pushing to another phone, from the list. */
  async remove(id: string) {
    if (id === this.thisId) return this.disable()
    try {
      await api.removePushPhone({ id })
      await this.load()
    } catch (e) {
      this.error = errorMessage(e)
      await quietly(e)
    }
  }

  /** Send one phone -- or all -- a notification saying they work. */
  async test(id?: string) {
    this.sent = null
    this.error = null
    try {
      const n = await api.testPush(id)
      this.sent = n === 1 ? 'Sent.' : `Sent to ${n}.`
      await this.load()
    } catch (e) {
      this.error = errorMessage(e)
      await quietly(e)
    }
  }
}

export const push = new PushStore()
