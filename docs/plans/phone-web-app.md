# The web app as a phone app: voice, notifications, calls

Written 5 December 2026 against `c443f55e`, on the branch
`web-app-voice-push-calls`. The first section records what the owner decided
and is settled; the rest is the design the code follows.

## Decisions (the owner, 5 Dec 2026)

- **Use the web version on a phone like any app**: added to the Home Screen
  (iPhone) or installed (Android), with voice mode, notifications and calls.
- **Voice mode in the browser**, on the server half the phone app already
  uses (`/v1/voice`).
- **Web Push is a notices channel**, even though it goes out through Apple's
  or Google's push service. It is encrypted end to end and outbound only;
  the web app itself stays reachable only over the tailnet. No Apple or
  Google account: the signing key is made by the vault.
- **Google's push is fine for Android** -- Web Push in Android's Chrome goes
  through it, the way Android's own push does. Nothing self-hosted (no
  UnifiedPush / ntfy).
- **Calls ring the phone by a push** ("Jatayu is calling"); answering opens
  voice mode. Unanswered, a call goes on through the chat as before (a
  Matrix call via FluffyChat when a chat runs). A web app can never ring the
  way CallKit does.

## Voice mode in a browser

`ui/src/lib/web-voice.ts` is the browser half of `jatayu_server::voice`'s
protocol, the same one `RemoteClient::voice_open` speaks for the phone app:
the microphone through an AudioWorklet (`ui/public/voice-worklet.js`),
resampled to 16 kHz mono, up as binary frames; speech down as
`(utterance, rate, samples)` frames, played by a port of the desktop's
playback queue, working sound and chime (`cue.rs`) in the speaker worklet;
`played` reported when an utterance's last sample has gone out; pause,
resume and clear as the desktop engine does them. The browser's own echo
cancelling keeps the assistant from hearing itself. The screen is kept awake
while a session runs (a locked phone stops the microphone).

What the server needed:

- A browser cannot put headers on a WebSocket. The gatekeeper moves
  `?protocol=` and `?tab=` from a socket's address into the headers every
  route reads, and requires the socket's `Origin` to be this server's -- the
  defence the protocol header gives every other request (another site's
  page can open a WebSocket anywhere with no preflight).
- `disallowed` watches a browser's sign-in (`Holder::Browser`): the session
  ends when the browser signs out or the sign-in runs out, and talking keeps
  the sign-in alive (`Sessions::keep_alive`) the way requests do.

## Notifications (Web Push)

`jatayu_service::push`. Turning notifications on in the web app
(Settings → Notices → Your phone, `push.svelte.ts`): the browser's
permission, from a tap; a subscription made with the vault's VAPID key
(`push_public_key`); the subscription handed to `add_push_phone`.

- **Storage**: one sealed secret (`Vault::push_secret`, owner `push`/`web`)
  holding the VAPID key (PKCS#8) and the phones (push address, browser keys,
  name, last reached). No schema step; it goes into backups with the rest.
  The interface never sees the key or a phone's address.
- **Sending**: RFC 8291 `aes128gcm` sealing and an RFC 8292 VAPID token
  (ES256), on `ring`; pinned by RFC 8291's worked example. Posted through
  the public-only client, and only to a known push service's host
  (`endpoint_audience`): Apple, Google, Mozilla, Microsoft. 404/410 forgets
  the phone. The contact a push service may write to is the project's URL,
  never the person's.
- **What a lock screen shows** follows the notices' rule: no private words
  (mail, health, money, accounts, the assistant's own).
- **The service worker** (`ui/public/sw.js`) shows every push (iOS takes the
  notifications away from a web app whose pushes show nothing), tags it so a
  newer one replaces the older, and on a tap brings the app forward on what
  it was about. The page's own notifications go through the worker too, with
  the same tag, so one thing is never shown twice.

### In the router

- `Channel::Push` ("your phone"), usable when a phone has notifications
  (`PersonNow::phone`).
- **What reaches the desktop reaches the phone** while the person is away
  from the desk and not using the app on a phone right now
  (`PersonNow::on_phone`, a touch in the last two minutes): a legacy notice
  delivered to the desktop is planned `[Push]` too. With no phone set up,
  everything is exactly as before -- turning a phone's notifications on is
  the person asking for this.
- "Their phone" (`phone_channel`) is the push when a phone has one, else
  the chat; a notice with answers prefers the chat when both can reach them
  (a reply there answers it). Away and the router's own choice use it.
- "On my phone" asked for lands wherever the phone is reached
  (`phone_stand_in`): a push without a phone set up becomes the chat, the
  chat without a chat running becomes a push.
- Must-reach escalation: desktop → push → chat → call.
- The proactive assistant counts a phone with notifications as its phone
  (`Situation::chat_ready`) and pushes when there is no chat.

## Calls

`jatayu_service::push::calls`. Every call goes through
`Service::call_owner` (notices, job updates, routines, the proactive
assistant):

1. **Ring**: an urgent push (topic `call`, kept 45 s) and a `Ring` event to
   every open app, which shows `IncomingCall.svelte`.
2. **Answer**: a tap on Answer -- never automatic, since a browser only lets
   a page start sound from a tap -- asks `answer_call`, opens the assistant
   in the call's conversation and starts voice mode; the first voice session
   to open after an answer is handed `VoiceInput::Say` with why it called.
3. **Unanswered** in 45 s: the ringing notification becomes a missed call,
   and the call goes on through the chat when one runs (which writes the
   message when nobody picks up there either). **Declined**: written to the
   chat, not rung again.

A page opened from the notification may have to sign in first. It posts
`/web/ring {call, token, action: "opening"}`, which holds the call 90 s more,
once; the token is a random secret only the sealed push carried, and does
nothing but that and Decline (the service worker's action on Android).
Answering always needs a signed-in page.

## Known limits

- iOS: notifications only in the app opened from the Home Screen (iOS 16.4
  or later); no call screen, no ringing lock screen; one notification sound.
- Voice works only while the app is open on screen.
- A browser session still ends after an hour unused or twelve hours in all,
  so a tapped notification often opens on the lock screen; the call is held
  while the password is typed.
- The native Android app (a WebView) has no Web Push; it shows the call card
  when it is open and gets the chat as before.
- Opening the app needs Tailscale connected on the phone; receiving a push
  does not.
