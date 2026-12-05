// A call ringing the person's phone, as this window shows it: the full-screen
// Answer / Decline card (`IncomingCall.svelte`), and what answering does.
//
// The server half is `jatayu_service::push::calls`. A call reaches a window
// two ways:
//
// - **The app is open**: a `ring` event (`onRing`) says a call is ringing,
//   and again when it has stopped -- answered elsewhere, declined, or given
//   up on after its forty-five seconds.
// - **A notification was tapped**: the service worker opens the app on
//   `/?call=<id>&token=<token>` (or tells the open app to). The token holds
//   the call a little longer while this page signs in (`/web/ring`), and the
//   card is shown once it has.
//
// Answering is always a tap on the card, never automatic: a browser only lets
// a page start sound from somebody's tap, and voice mode is sound. The tap
// asks `answer_call`, opens the assistant in the call's conversation, and
// starts voice mode there; the computer then has the assistant say why it
// called, as on a call through the chat.

import { untrack } from 'svelte'
import { agent } from './agent.svelte'
import { api, isWeb, onRing } from './api'
import { app, errorMessage, quietly } from './state.svelte'
import type { ConversationId, Ring } from './types'
import { voice } from './voice.svelte'
import { warmBrowserVoiceAudio } from './web-voice'

/** How long Answer waits for a voice session that was running to end. */
const STOP_WAIT_MS = 3_500

/** A call this page was opened on, from its notification. */
interface Opened {
  call: string
  token: string
}

class Calls {
  /** The call ringing now, if one is. */
  ringing = $state<Ring | null>(null)
  /** Answer was tapped, and voice mode is on its way. */
  answering = $state(false)
  /** Why the last answer did not go through, for the card. */
  error = $state<string | null>(null)

  #opened: Opened | null = null
  /** A conversation a tapped notification was about, to open once signed in. */
  #conversation: ConversationId | null = null
  /** Calls answered or declined here: never shown again, whatever a late
   *  answer to `ringing_calls` says. */
  #decided = new Set<string>()
  /** Which catch-up is the latest; an older one's answer is dropped. */
  #asked = 0

  constructor() {
    onRing((ring) => this.#heard(ring))
    app.onLock(() => {
      this.ringing = null
      this.answering = false
      this.error = null
    })
    // Signed in, or back from the lock screen: whatever rang meanwhile, and
    // the call this page was opened on.
    $effect.root(() => {
      $effect(() => {
        if (app.screen === 'main') untrack(() => void this.#catchUp())
      })
    })
  }

  /**
   * An address a notification opened, or asked the open app to open
   * (`public/sw.js`): a call to pick up, or a conversation to show. The
   * page's own address is tidied afterwards, so a reload does not do it
   * again.
   */
  openAddress(address: string) {
    let params: URLSearchParams
    try {
      params = new URL(address, location.origin).searchParams
    } catch {
      return
    }
    const call = params.get('call')
    const token = params.get('token')
    const conversation = params.get('conversation')
    if (call && token) this.openedOn(call, token)
    else if (conversation) {
      this.#conversation = conversation
      if (app.screen === 'main') void this.#catchUp()
    }
  }

  /** A call to pick up, from its notification. */
  openedOn(call: string, token: string) {
    this.#opened = { call, token }
    // Held for the sign-in, before anything else -- the ring would
    // otherwise run out while a password is typed.
    void fetch('/web/ring', {
      method: 'POST',
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json', 'X-Jatayu-Web': '1' },
      body: JSON.stringify({ call, token, action: 'opening' }),
    }).catch(() => {})
    if (app.screen === 'main') void this.#catchUp()
  }

  #heard(ring: Ring) {
    if (this.#decided.has(ring.id)) return
    if (ring.ringing) {
      this.ringing = ring
      this.error = null
    } else if (this.ringing?.id === ring.id && !this.answering) {
      this.ringing = null
      closeNotification(ring.id)
    }
  }

  async #catchUp() {
    const conversation = this.#conversation
    this.#conversation = null
    if (conversation) void openConversation(conversation)
    const asked = ++this.#asked
    try {
      const ringing = (await api.ringingCalls()).filter((r) => !this.#decided.has(r.id))
      // Answered, declined or asked again meanwhile: this answer is old.
      if (asked !== this.#asked || this.answering) return
      const opened = this.#opened
      this.#opened = null
      const wanted = opened ? ringing.find((r) => r.id === opened.call) : undefined
      const ring = wanted ?? ringing[0]
      if (ring) this.ringing = ring
      else if (opened && !this.#decided.has(opened.call)) this.error = 'You missed the call.'
    } catch (e) {
      await quietly(e)
    }
  }

  /** Pick up: from a tap on Answer. */
  async answer() {
    const ring = this.ringing
    if (!ring || this.answering) return
    // Inside the tap, before anything is awaited: a browser starts audio
    // only from one, and voice mode opens a few round trips from now.
    if (isWeb) warmBrowserVoiceAudio()
    this.#decided.add(ring.id)
    this.#asked += 1
    this.answering = true
    this.error = null
    try {
      const { conversation } = await api.answerCall(ring.id)
      closeNotification(ring.id)
      // Already talking in the call's own thread: the computer told that
      // session what the call is about, and it is picked up.
      if (voice.active && conversation && agent.conversationId === conversation) {
        this.ringing = null
        return
      }
      // Already talking in another thread: that conversation ends first, so
      // the call's own can open in its place.
      if (voice.active) {
        await voice.stop()
        const until = Date.now() + STOP_WAIT_MS
        while (voice.active && Date.now() < until) await new Promise((r) => setTimeout(r, 100))
      }
      // The assistant on screen, in the call's conversation.
      if (conversation) await openConversation(conversation)
      else {
        if (!agent.open && app.section !== 'assistant') await agent.toggle()
        if (!agent.conversationId) await agent.load()
      }
      this.ringing = null
      await voice.start()
      if (voice.error) this.error = voice.error
    } catch (e) {
      this.error = errorMessage(e)
      this.ringing = null
      await quietly(e)
    } finally {
      this.answering = false
    }
  }

  /** Not now: the computer writes it instead, and does not ring again. */
  async decline() {
    const ring = this.ringing
    if (!ring) return
    this.#decided.add(ring.id)
    this.#asked += 1
    this.ringing = null
    closeNotification(ring.id)
    try {
      await api.declineCall(ring.id)
    } catch (e) {
      await quietly(e)
    }
  }

  /** Put the card's message away. */
  dismiss() {
    this.error = null
  }
}

/** Show the assistant on `conversation`, as a tapped notification asks. */
async function openConversation(conversation: ConversationId) {
  try {
    if (!agent.open && app.section !== 'assistant') await agent.toggle()
    if (!agent.conversationId) await agent.load()
    if (agent.conversationId !== conversation) await agent.openThread(conversation)
  } catch (e) {
    await quietly(e)
  }
}

/** Take the call's notification down, where the service worker shows one. */
function closeNotification(call: string) {
  if (typeof navigator === 'undefined' || !('serviceWorker' in navigator)) return
  void navigator.serviceWorker
    .getRegistration()
    .then((r) => r?.getNotifications({ tag: `call-${call}` }))
    .then((shown) => shown?.forEach((n) => n.close()))
    .catch(() => {})
}

export const calls = new Calls()

/**
 * Start what a phone's web app needs once, as the page loads: the service
 * worker, the address a notification opened, and the worker's word when a
 * notification is tapped while the app is already open. Nothing outside the
 * web app.
 */
export function startCallsAndNotifications(register: () => unknown) {
  if (typeof window === 'undefined') return
  void register()
  if (location.search) {
    const params = new URLSearchParams(location.search)
    if (params.has('call') || params.has('conversation')) {
      calls.openAddress(location.href)
      params.delete('call')
      params.delete('token')
      params.delete('conversation')
      const rest = params.toString()
      history.replaceState(history.state, '', location.pathname + (rest ? `?${rest}` : ''))
    }
  }
  navigator.serviceWorker?.addEventListener('message', (event: MessageEvent) => {
    const data = event.data as { type?: unknown; address?: unknown } | null
    if (data?.type === 'jatayu:open' && typeof data.address === 'string') {
      calls.openAddress(data.address)
    }
  })
  // A listener added this way does not start the worker's messages by
  // itself everywhere; this does, and one sent before now is delivered.
  navigator.serviceWorker?.startMessages()
}
