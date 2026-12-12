# The app lock: Face ID on a phone

Somebody holding an unlocked phone can open any app on it. The app lock asks
who they are before Jatayu shows anything: Face ID, Touch ID, a fingerprint or
the phone's own passcode. It is a setting of the phone, off until turned on, in
Settings → Vault → Security.

It is a lock on the *app*, not on the vault. The vault stays open on the
computer that holds it, the phone stays paired, and the password is neither
asked for nor kept. What it guards is the screen.

## What it does

- **Starting the app** finds it locked.
- **Coming back** to it after being away for longer than the person chose
  (every time, 1, 5 or 15 minutes; 1 to begin with) finds it locked.
- **Lock now** (More → Lock) and the idle timer ("Lock after") lock the app
  this way instead of asking for the vault's password, while it is on.
- **The app switcher** keeps no picture of the last screen, only a blank one.
  Opened straight from Jatayu its card is still the app itself, running, until
  another app is chosen: on both systems that is not yet leaving.
- While locked, everything already running goes on: the connection, a voice
  conversation, something being read aloud, the sync, the focus guard.
- A vault locked on the computer still asks for its password, after this.
- Turning it on or off asks for the person first, so nobody turns on a lock the
  phone cannot open, and a borrowed phone cannot quietly lose it.

## Who does what

```text
jatayu-phone (Swift, Kotlin)   asks the person; knows how long the app was
                               away; covers the app switcher's picture
jatayu-app/src/applock         decides: locked or not. Keeps app-lock.json
ui/src/lib/applock.svelte.ts   covers the page, and asks
```

**The shell decides, not the page.** The page is suspended in the background,
so its own clock and its own word for "I was away" cannot be trusted to be in
time: a message sent as it is put away may only arrive when it is back. The
native side notes both moments itself, on a clock that keeps counting while the
phone sleeps.

**The page covers itself as it is put away**, before anybody has decided
anything, and takes the cover off once the shell says it is not locked. So what
was on screen is not there for a moment when the app returns.

**The page asks by itself once, on each return**, and after a no leaves it to
the button. Not even once if a prompt was up as the page went away: before
Android 11 the passcode is asked for on a screen of the system's own, and a no
there brings the page back, to be asked again for ever.

**Going back closes nothing under the cover.** Android's button leaves the app
while it is locked (`back.hold`, `MainActivity.kt`), and the iPhone's swipe from
the edge does nothing.

**A setting that cannot be read is on.** `app-lock.json` missing is a phone
that never turned it on; there and not readable is taken as locked every time.
The phone's passcode always opens it, so this costs nobody their app.

### Native commands

| Command | Arguments | Answer |
|---|---|---|
| `lockStatus` | -- | `{ method, reason }` |
| `lockAsk` | `{ reason }` | `{ outcome, why }` |
| `lockWatch` | `{ on }` | `{}` |
| `lockAway` | -- | `{ ms }` |

- `method`: `"faceId"`, `"touchId"`, `"opticId"`, `"biometrics"` (Android, which
  does not say which), `"passcode"` (no face or finger set up, or not allowed),
  or null when the phone cannot ask at all; `reason` then says why, in a
  sentence for a person ("Set a passcode on this iPhone first").
- `lockAsk` shows the system's prompt, with the passcode as the way out.
  `outcome`: `"yes"`, `"cancelled"` (by the person, or by the app being put
  away), `"no"` (refused, or the phone cannot ask), with `why` in a sentence or
  null. Asking while a prompt is up ends that prompt, which answers
  `"cancelled"`. Asked before the app is in front, it waits until it is.
- `lockWatch`: from now on note when the app leaves the front, and cover the
  app switcher's picture. Off: stop both.
- `lockAway`: how long the app was away since this was last asked, in
  milliseconds, and forget it; 0 if it was not.

"Away" is the app off the screen: iOS's background, Android's stopped activity.
Control Center, a notification pulled down and the prompt itself are not away.

### Shell commands

All answer the same view, `AppLockView`:
`{ seq, on, afterSeconds, locked, method, reason }`. `seq` grows with every
view given out: the page keeps the newest and drops one that arrives late.

| Command | Does |
|---|---|
| `app_lock_status` | nothing; what is true now, asked again after a setting was not saved |
| `app_lock_unlock` | asks. Cancelled, the view still says `locked`; refused, an error with the sentence |
| `app_lock_returned` | the page is on screen, for the first time or again: locks if the app was away too long, or if the phone cannot say |
| `app_lock_now` | locks, if it is on |
| `app_lock_set { on, afterSeconds }` | saves. Asks first when `on` changes; cancelled, the view says what it was |

### How each system asks

| | iPhone | Android |
|---|---|---|
| Prompt | `LAContext`, `.deviceOwnerAuthentication` | `androidx.biometric`, `BIOMETRIC_WEAK or DEVICE_CREDENTIAL` |
| Away | `UIScene.didEnterBackground` / `willEnterForeground`, `CLOCK_MONOTONIC` | the activity stopped / started, `elapsedRealtime` |
| App switcher | a plain view over the window | `setRecentsScreenshotEnabled(false)`; before Android 13, `FLAG_SECURE`, which stops screenshots of the app too |

A Mac and a Windows PC have the same thing to offer (Touch ID, Windows Hello).
`applock` is the place for it: a module for each beside the phone's, and the
commands registered in `lib.rs`.

## What it does not do

- **Notifications** still show what they say on the phone's lock screen. That
  is the phone's own setting for the app.
- **The device's token** stays where it was: the iPhone's keychain, Android's
  private storage. Holding it behind Face ID as well would stop everything the
  app does with nobody looking -- the sync, and the routines if a phone ever
  has a vault of its own.
- **The vault's password** when the computer has locked the vault is still
  typed. A device that opens the vault by itself is another switch ("Open this
  vault when I connect from this device").
