// The web app's service worker: notifications on a phone (or any browser)
// that added the app to its home screen and turned them on.
//
// It does two things and nothing else -- no caching, no offline copy: the
// app is only ever served by the computer holding the vault, over the
// tailnet, and a stale copy of it would be worse than none.
//
// 1. A push arrives (`jatayu_service::push`): Apple's or Google's push
//    service woke this worker with a message sealed for this browser alone,
//    which the browser has already opened. Show it. Every push shows a
//    notification -- iOS takes the notifications away from a web app whose
//    pushes show nothing -- and a newer one with the same tag replaces the
//    older (a notice's key, a call's id).
// 2. A notification is tapped: bring the app forward, or open it, on what
//    the notification was about. A call's "Decline" (where the browser
//    shows actions -- Android does, iOS does not) is said to the server with
//    the call's token, which only the sealed push carried; no sign-in is
//    needed for that, and it can do nothing else.
//
// Plain JavaScript, served as it is from `/sw.js` (never a hashed build
// file: a service worker's address must stay the same for the browser to
// look for a newer one).

/* eslint-env serviceworker */

self.addEventListener('install', () => {
  // A new version takes over at once rather than waiting for every tab of
  // the old one to close.
  self.skipWaiting()
})

self.addEventListener('activate', (event) => {
  event.waitUntil(self.clients.claim())
})

/** What a push says (`jatayu_service::push::Payload`). */
function readPush(event) {
  try {
    return event.data ? event.data.json() : null
  } catch {
    return null
  }
}

self.addEventListener('push', (event) => {
  const push = readPush(event) || { kind: 'notice', title: 'Jatayu', tag: 'jatayu', url: '/' }
  const call = push.kind === 'call'
  const options = {
    body: push.body || undefined,
    tag: push.tag || undefined,
    // A call keeps ringing on screen until it is answered, declined or
    // replaced by the missed call; anything else may go on its own.
    requireInteraction: call,
    renotify: call,
    icon: '/icon-192.png',
    badge: '/icon-192.png',
    vibrate: call ? [400, 200, 400, 200, 400, 200, 400] : undefined,
    data: {
      kind: push.kind,
      url: push.url || '/',
      call: push.call || null,
      token: push.token || null,
      conversation: push.conversation || null,
    },
    actions: call
      ? [
          { action: 'answer', title: 'Answer' },
          { action: 'decline', title: 'Decline' },
        ]
      : [],
  }
  event.waitUntil(self.registration.showNotification(push.title || 'Jatayu', options))
})

/** Tell the server about a call, proved by its token. */
function ring(data, action) {
  if (!data.call || !data.token) return Promise.resolve()
  return fetch('/web/ring', {
    method: 'POST',
    credentials: 'same-origin',
    headers: { 'Content-Type': 'application/json', 'X-Jatayu-Web': '1' },
    body: JSON.stringify({ call: data.call, token: data.token, action }),
  }).catch(() => {})
}

/** Where the app should open for a tapped notification. */
function addressFor(data, action) {
  if (data.kind === 'call' && action !== 'decline' && data.call && data.token) {
    return `/?call=${encodeURIComponent(data.call)}&token=${encodeURIComponent(data.token)}`
  }
  if (data.conversation) return `/?conversation=${encodeURIComponent(data.conversation)}`
  return data.url || '/'
}

self.addEventListener('notificationclick', (event) => {
  const data = (event.notification && event.notification.data) || {}
  event.notification.close()
  if (event.action === 'decline') {
    event.waitUntil(ring(data, 'decline'))
    return
  }
  const address = addressFor(data, event.action)
  event.waitUntil(
    (async () => {
      // Opening the app comes first: a browser lets a worker open or focus a
      // window only for a moment after the tap, and the computer may be slow
      // to answer. The call is held while the app opens (and its person signs
      // in) -- said here without waiting, and said again by the page.
      const holding = data.kind === 'call' ? ring(data, 'opening') : Promise.resolve()
      const windows = await self.clients.matchAll({ type: 'window', includeUncontrolled: true })
      // The main window, not a window of one app (`/?window=mail`), which
      // shows nothing but that app and does not listen for this.
      const open = windows.find((w) => {
        const url = new URL(w.url)
        return url.origin === self.location.origin && !url.searchParams.has('window')
      })
      if (open) {
        // The app is already running: it opens what was tapped itself,
        // without a reload that would cost it its sign-in state.
        open.postMessage({ type: 'jatayu:open', address })
        if ('focus' in open) await open.focus().catch(() => {})
      } else {
        await self.clients.openWindow(address)
      }
      await holding
    })(),
  )
})
