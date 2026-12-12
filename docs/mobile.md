# Jatayu on a phone

The same application on Android and iOS, built by Tauri from the
same crate and the same `ui/`. This page is how it is put together, how to
build and test it, and the rules every change to the interface follows so
that it keeps working on a phone.

## What the phone app is

**Always a remote client.** The vault, its search index, the models, mail
sync, the routines and the briefs stay on the computer that holds the vault.
The phone pairs with it once -- Settings → Vault → Share on the network
there, a pairing link here -- and from then on every command the interface
runs goes to that computer over TLS, pinned to the certificate the link
named. Exactly what a desktop window looking at another computer's vault
already did (`crates/jatayu-app/src/remote.rs`); the phone just never
offers a vault of its own.

What the phone has that the desktop's remote window does not: it reconnects
to the last computer it paired with when it starts, its interface is laid
out for a phone (below), and it does three things only a phone can -- sends
its own app usage to Screen time, enforces Screen time's limits on itself,
and sends its health data to Health (see "App usage, the focus guard and
health data" below). It can also ask for Face ID or a fingerprint before it
shows anything (`docs/plans/app-lock.md`). What it does not have: the tray,
OS-wide keys, the small windows that work over other applications, windows of
one app, serving a vault, the desktop's screen time collectors, recording a
meeting, wake word, voice typing into other apps. Talking to the assistant
goes to the computer too: see "Voice" below.

```text
crates/jatayu-app/
  src/lib.rs        the desktop's modules are cfg(desktop); run() hands a
                    phone build to mobile::run()
  src/mobile.rs     the phone's builder: one window, the commands a remote
                    client needs, logcat
  src/remotes.rs    paired computers; on Android the token is in the app's
                    private storage (tokens.json), not a keychain
  src/phone/        the phone's own half: phone.json, the sync with the
                    computer, the phone_* commands of its settings page
                    (platform/ is what differs between Android and iOS)
  src/applock/      Face ID or a fingerprint before the app shows anything
  gen/android/      the Android project, committed: manifest, MainActivity
                    (the screen's edges and the keyboard, told to the page)
crates/jatayu-phone   the plugin that reads and applies on the phone: app
                      usage, the focus guard, health data, the app lock's
                      prompt (a module each in src/, android/ Kotlin, ios/
                      Swift); called from Rust only
crates/jatayu-vault   set_app_dirs: where a platform with no $HOME keeps
                      settings
crates/jatayu-server  `speech` is a default feature the phone turns off
```

## Building and running on Android

One-time, on Ubuntu, without root:

- Android SDK in `~/Android/Sdk` with an NDK, platform 36 and build tools
  (`sdkmanager --install "ndk;28.2.13676358" "platforms;android-36"
  "build-tools;36.1.0" platform-tools emulator`), and an emulator image
  (`"system-images;android-36;google_apis;x86_64"`).
- A JDK (not just a JRE) -- an unpacked Temurin under `~/.local/share/jdk/`
  is found by the environment script.
- `rustup target add aarch64-linux-android x86_64-linux-android`.

Then, every time:

```sh
. scripts/android-env.sh                  # SDK, NDK, JDK, node, cargo on PATH
cd crates/jatayu-app
cargo tauri android build --debug --target x86_64 --apk     # the emulator
cargo tauri android build --debug --target aarch64 --apk    # a real phone
adb install -r gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

A debug build is signed with the debug key and installs straight over USB or
`adb`. The interface is built into it (`npm run build` runs first), so a
change to `ui/` needs a rebuild to show on the phone; for quick work on the
interface use the browser check below.

**A real phone.** A debug build works, but its library carries its debug
information (over 500 MB). For a phone, build a release and sign it -- with
the debug key while testing, so it installs over USB with no keystore of its
own (a real signing key is a decision for publishing, and an app signed with
one key cannot be updated in place by one signed with another):

```sh
cargo tauri android build --target aarch64 --apk        # ~13 min, 94 MB unsigned
BT=~/Android/Sdk/build-tools/36.1.0
APK=gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk
$BT/zipalign -f -p 4 $APK /tmp/aligned.apk
$BT/apksigner sign --ks ~/.android/debug.keystore --ks-pass pass:android \
  --key-pass pass:android --out jatayu.apk /tmp/aligned.apk
adb install -r jatayu.apk        # USB debugging on, or `adb pair` for wireless
```

The phone needs Android 8.0 or later, and to reach the computer: the same
Wi-Fi, or Tailscale on both, with Settings → Vault → Share on the network on
the computer listening on an address the phone can reach.

**The emulator**, headless, with nothing on the desktop's screen or
speakers:

```sh
avdmanager create avd -n ky_pixel7 -k "system-images;android-36;google_apis;x86_64" -d pixel_7
emulator -avd ky_pixel7 -no-window -no-audio -gpu host -no-boot-anim &
adb shell wm density 480     # a 360 px wide phone; `wm density reset` after
```

**A vault to pair with**: `scripts/phone-test-vault.sh` makes a throwaway
vault with something in every app and serves it with a pairing link, all
under `~/.cache/jatayu-phone-test/testserver` so nothing touches your own vault or
settings. On the emulator, `adb reverse tcp:7397 tcp:7397` makes the link's
`127.0.0.1:7397` this machine's. The password is `phone-test-pass`.

**Logs**: `adb logcat -s Jatayu` is the shell's own log (`mobile::Logcat`);
`adb logcat | grep RustStdoutStderr` is everything else the process printed.

**Driving the app's webview from a script**: Playwright attaches to it over
adb -- `const [device] = await _android.devices(); const page = await (await
device.webView({ pkg: 'app.jatayu.Jatayu' })).page()` -- and from there
it is an ordinary page: evaluate, screenshot, locators. A real touch is `adb
shell input tap X Y` at the element's centre times `devicePixelRatio`;
Android's back button is `adb shell input keyevent KEYCODE_BACK`.

## The phone layout

One question decides it, asked of the screen: is it narrow (under 640 px), or
short and not wide (a phone on its side)? `lib/phone.svelte.ts` answers it as
`phone.on` for script and `data-phone` on `<html>` for CSS. It is the screen's
question, not the shell's: a phone's browser on web access gets the same
layout. Which shell commands exist is `mobileShell` in `lib/api.ts`, a
separate matter (the mock takes `?mobile` to stand in for it).

### The frame

- **Top bar** (`TopBar.svelte`): the open app's header, under the status bar.
  Between the button that opens the sidebar's drawer -- or the way back, on a
  page opened over a list -- and the search button are the name of the place,
  what can be done there, and whatever is playing. See "The top bar is the
  app's header" below.
- **Bottom bar** (`BottomBar.svelte`): four apps the person chose and More.
  More opens every app, Settings and Lock, and "Edit bar" to choose the four
  (`lib/phonebar.svelte.ts`, kept on the device). It steps aside while the
  keyboard is up.
- **Sidebar**: always folded on a phone, so it is a drawer from the left
  edge, opened by the top bar's button, closed by choosing a row, tapping the
  scrim, or back.
- **The assistant** opened over an app covers the screen down to the bottom
  bar, which stays; its close button, back, or the app's own tab in the bar
  put it away. Its own app (Assistant) opens on a conversation -- the last
  one, else a new one -- and back shows the list of them.
- **Back**: Android's back button, or on an iPhone a swipe in from the left
  edge, closes whatever is topmost (`back` in `lib/phone.svelte.ts`).
- **Settings** takes the stage, as on the desktop.

### Rules for every app

**Everything for a phone goes under `data-phone`.** In a component,
`:global([data-phone]) .thing { ... }`; in app.css, `[data-phone] .thing`.
Nothing a phone needs may change how the desktop looks: the check below
compares desktop screenshots before and after.

**The top bar is the app's header.** An app draws no header of its own on a
phone. It says what its header holds, and the top bar draws it:

```ts
import { inTopBar } from '../lib/topbar.svelte'

inTopBar(() => ({
  title: 'All inboxes',
  detail: '9 unread',
  actions: [
    { id: 'compose', label: 'Compose', icon: 'pencil', primary: true, run: compose },
    { id: 'filter', label: 'Filter', icon: 'filter', on: narrowed, menu: filterMenu },
    { id: 'sync', label: 'Sync now', icon: 'refresh', busy: syncing, run: sync },
  ],
}))
```

Call it while a component sets up. The function is read as state, so the bar
follows whatever it reads; `null` says this component has nothing on screen
just now, and the newest component that has something has the bar. A screen
that says nothing gets its app's name. A pane -- one of several an app swaps
under one heading -- has no bar of its own: it adds its buttons to its page's
with `alsoInTopBar(() => [...actions])`. `lib/topbar.ts` has every field with
what it is for; these are the rules:

- **Title and detail** are what the desktop's header says: where this is, and
  how much is in it. Short: the detail is the first thing cut. While a filter
  narrows the list, the detail says which ("High priority · 3 tasks").
- **Actions** go in order of importance. Those that fit are drawn; the rest
  are rows of the ⋯ menu by themselves, so nothing needs to be left out for a
  narrow screen. One at most is `primary` -- what people open the app to do --
  and it is first. Rare things go in `more`, which is only ever the menu; the
  thing's own right-click menu will do, as rows that repeat an action are left
  out.
- **One button for everything that narrows or orders a list**: an action
  `filter`, with `on` while something is in force and a `menu` with a row to
  clear it. Not a row of chips under the bar.
- **`views`** for other ways to see the same place (day, week, month; unread,
  all, saved): the title opens them. **`step`** for a screen that is one day,
  week or month of many.
- **At most one strip under the bar**, and only one that tells people
  something at a glance and that they move through all day -- mail's tabs with
  their counts, a board's columns. Everything else starts with the content.
- **A line to add something by** is tucked away (`class="tucked"` in app.css,
  with `class:out` while it holds something) and the primary action focuses
  it. The focus has to happen in the press itself, or a phone does not raise
  its keyboard.
- **What went wrong** with something done from the bar is `problem`, a sentence
  drawn under it: an error at the foot of a form is out of sight of the Save
  that caused it. The desktop's copy on the page goes inside `{#if !phone.on}`.
  While a save is running the way back is `disabled`, or its answer comes to
  nobody.
- **The search button** is drawn where the app has something to search
  (`AppModule.search` in `lib/apps.ts`). Elsewhere its room goes to the
  actions, and "Find a command" to the ⋯ menu; `search: false` does the same
  for a screen that needs the room.
- The desktop's own header goes inside `{#if !phone.on}`, or takes
  `desktop-only` when something is bound to what is in it. Delete the phone
  rules for what a phone no longer draws.

`TodoView.svelte` is the worked example: the header, the capture line and the
filters were half the screen.

**A list and what was opened from it.** A desktop app shows them side by
side; a phone shows the list, then the opened thing over the whole screen.
`details` in `lib/phone.svelte.ts` keeps one flag per app: call
`details.open('<section>')` when the person opens something from the list,
give the opened thing's `inTopBar` a `back` that calls
`details.close('<section>')`, and render one or the other when
`details.isOpen('<section>')` says so. `App.svelte` makes back close it. With
`back` the bar has no drawer button and no search button: the room is the
page's actions' (a page that is itself a list, a folder in a folder, asks for
the search with `search: true`). A page that says its own name in large type
leaves `title` out, and the way back says where it goes.

A layer that covers the top bar -- a full-screen viewer, a sheet -- is outside
all this and has a header of its own, with `PhoneBack` or a close button in it.

**Back closes layers.** Any sheet, dialog, picker or editor that opens over
the screen calls `closesOnBack(() => open, () => (open = false))` while it
sets up, so Android's back button closes it rather than leaving the app.

**The screen's edges.** Anything laid against an edge pads itself by
`var(--safe-top)`, `--safe-bottom`, `--safe-left`, `--safe-right`: the status
bar, the gesture bar, a notch. The frame already does; a full-screen layer of
an app's own has to.

**Fingers, not a pointer.**

- Controls at least 44 px tall where there is room, never under 32; the
  check reports anything under 24.
- Nothing only on hover. A row's actions that appear on hover are always
  shown on a phone, or are in its long-press menu (`contextmenu` -- Android
  fires it on a long press, and `lib/longpress.ts` raises it on iOS, whose
  webview does not).
- No keyboard hints (`<kbd>` is hidden on a phone, and a `title` with a
  shortcut is never the only label).
- Inputs at 16 px or more, or iOS zooms the page into them (app.css does
  this for `input`, `textarea` and `select`).
- `.phone-only` and `.desktop-only` show or hide a whole element.

**One column.** Side panels, inspectors and second columns stack below, open
as a sheet, or become a page of their own with a way back. Toolbars go in the
top bar; nothing scrolls sideways except a strip meant to (tabs, a row of
covers).

**Shared files.** `app.css`, `App.svelte`, `TopBar`, `BottomBar`, `Sidebar`,
`phone.svelte.ts` and `api.ts` hold the frame. A change to one of them is a
change to every app; make it deliberately, not as part of one app's pass.

## Checking it

```sh
cd ui
node scripts/phone/check.mjs --apps mail          # one app: 3 sizes x Chromium and WebKit
node scripts/phone/check.mjs                      # everything
node scripts/phone/check.mjs --desktop --out /tmp/before   # before a change...
node scripts/phone/check.mjs --desktop --out /tmp/after    # ...and after
python3 scripts/phone/compare.py /tmp/before /tmp/after
```

`check.mjs` opens each app on the mock backend at three phone sizes (360 x
780, 393 x 852, 412 x 915) in Chromium -- Android's webview -- and WebKit --
the iPhone's -- runs the scenarios in `scripts/phone/scenarios/<app>.mjs`
to reach each screen, keeps a screenshot of each, and reports: anything cut
off by the screen's edge or scrolling sideways, the end of a list that cannot
be scrolled clear of the bottom bar, page errors (all three fail the run),
controls under 24 px and controls covered by something else (reported). Add a
scenario for every screen an app has: the list, an item opened, its editor,
its dialogs and menus, an empty state. `helpers.mjs` has `barAction`,
`barView` and `menuRow` for what is in the top bar, wherever there was room to
draw it.

Overflow is measured against the screen's width, not the window's: a phone's
browser lays a page wider than its screen out wider and zooms out to fit, and
`innerWidth` grows with it. Such a page fails as "laid out wider than the
screen by ..." naming what widened it, shown or not -- the usual culprit is
something placed `absolute` inside a scrolling strip whose own box is not its
containing block (a hidden live region at the end of a toolbar was one).

On a busy machine the dev server cannot keep up with a page load per screen;
serve a development build instead -- `NODE_ENV=development npx vite build
--mode development --outDir /tmp/ky-dist && npx vite preview --outDir
/tmp/ky-dist --port 5491` -- and pass `--url http://localhost:5491`. Without
`NODE_ENV` the build is a production one and has no mock (it fails every
screen with "could not start"). The scenarios that reach into a store
(`import('/src/lib/...')`: Files, Money and a few of the shell's) need the
dev server, which serves the sources.

Smoothness is for the emulator (below), but a list's scrolling can be
compared in Chromium first: the mock takes `?longjournal[=N]` for a journal
long enough to fling, and a CPU throttle of 20x
(`Emulation.setCPUThrottlingRate` over CDP) shows what a phone shows -- 6x
hid the journal's jank that the emulator found.

The mock's clock is stopped at one moment and its shuffles are seeded, so two
runs show the same screens; young Jatayu, the assistant's bird, is animated
and is the one thing that always differs.

Then on the emulator, the real Android webview: build, install, pair with the
test vault, and `node scripts/phone/android-sweep.mjs` goes through every app
with real touches -- each app's home, its first item opened and back, a fling
of its list timed frame by frame, the drawer, the keyboard, turning the phone
and leaving the app for 15 seconds -- and reports startup time and memory.

The app lock has a script of its own, since it answers the system's prompt:
`adb shell locksettings set-pin 1234`, then `node
scripts/phone/android-applock.mjs --long`, then `adb shell locksettings clear
--old 1234`. It does not go through Playwright, which tells a page it is
attached to that it is always on screen.

## Where it stands

Checked on the emulator (Android 16, x86_64) with a debug build, paired over
TLS with a test vault served from this machine:

- every app opens from the bar or More, renders inside the screen's edges,
  and an item opened from a list closes again on back (the sweep);
- the typed assistant streams its reply (1.4 s with a stand-in model), and a
  spoken turn goes the whole way round -- heard, answered, spoken back;
- the keyboard keeps the field in sight and the bar out of the way; turning
  the phone; leaving the app and coming back reconnects;
- scrolling at 48-60 fps on the emulator's software renderer, the journal
  included (it was 10 before its list stopped being virtualised on a phone);
  first frame about 1.3-2 s, interface ready about 9-10 s, 200 MB;
- the phone's own half (expected to be verified with the recipe in "Testing
  it on the emulator" below): usage access granted, apps launched with adb
  arrive in the test vault's Screen time under the emulator's name; a limit
  naming Chrome's package covers Chrome within a second of it opening, with
  the guard's notification showing and the service back after a reboot, and
  after the app was swiped from Recents (the restarted guard still blocked
  the app); the debug build's seeded day of Health Connect records arrives
  in a source of its own in Health, and a second sync adds nothing.

And in the browser check: all 579 scenarios at three phone sizes in Chromium
and WebKit, with the desktop's screens compared before and after.

Not yet known, or not done:

- **A real phone.** Nothing has run on hardware: the microphone and speaker
  (the emulator's do not reach this machine; voice was tested with a clip as
  the microphone), real performance, the gesture bar and notches. Android 8.0
  is the minimum: a Nexus 5X or 6P (8.1) qualifies, a Nexus 5 (6.0) does not.
- **iOS** on hardware, and a spoken turn there -- see below.
- **No push notifications.** The phone hears of new mail, briefs and the
  assistant's questions only while the app is open; a closed app is told
  nothing.
- **Adding files from the phone** (Files' Add, a picture in the composer)
  uses the webview's own file chooser, which has not been tried on Android.
- **Size.** The release library is 87 MB, the APK 89 MB: the whole service
  crate is linked in for its types and the remote client, though the phone
  runs none of it. Trimming that to what a remote client needs is a job of
  its own.
- **Landscape** was checked app by app on each app's first screen; a few
  deeper screens on their side are untested (the journal with its month
  unfolded leaves little room for the list).
- **The guard on a real phone.** Phones whose makers stop background
  services hard (the "battery" permission is what the settings page offers
  against it) have not been tried, nor has Health Connect as the Play app on
  Android 9 to 13.
- **Syncing after the app is swiped away.** Swiping Jatayu out of Recents
  ends its process (Tauri exits when its activity is destroyed). Android
  restarts the guard's service by itself, and it goes on enforcing the
  limits it was last given, but nothing is sent to the computer, and no new
  limits arrive, until the app is opened again.

## Icons

Every icon comes from the SVGs in `crates/jatayu-app/icons/` and `make icons`
(see the Makefile for what goes where). For the phones:

- **Android** has an adaptive icon in three layers, named in `icons.json`:
  `icon-android-background.svg` (the midnight, filling the 108dp canvas),
  `icon-android-foreground.svg` (the wing alone, inside the 66dp circle no
  launcher's mask cuts into) and `icon-android-monochrome.svg` (the wing as
  one flat shape, which Android 13 tints for themed icons). The legacy
  square and round icons are made from the same layers. Android 12's splash
  screen draws the launcher icon on `@color/jatayu_midnight`
  (`res/values-v31` and `values-night-v31`).
- **iOS** is above, under iOS.
- **The web version** (over the tailnet) has `ui/public/`: `icon-192.png`
  and `icon-512.png` come from `make icons`; `favicon.ico` is the 48px
  render saved at 16, 32 and 48, and `apple-touch-icon.png` (180px) and
  `icon-maskable-512.png` are `icon-ios.svg` flattened onto `#161a4d`, made
  once by hand the way the iOS set is.

## Voice

Talking to the assistant on the phone is the desktop's own voice transport
(`crates/jatayu-app/src/voice`, `audio`) on the phone's microphone and
speaker -- cpal over AAudio, echo cancelling and noise suppression in sonora
-- with the session running on the computer. `RemoteClient::voice_open`
opens it over one WebSocket, `/v1/voice` (`crates/jatayu-server/src/voice.rs`):
microphone audio up as 16 kHz PCM, the voice's audio and the session's events
down. The computer's models hear and speak; the phone needs none. A desktop
window looking at another computer's vault talks the same way now.

A phone can use its own instead: "On this phone", in Settings → Models, chooses
the recogniser and the voice Android or iOS comes with, for this phone alone. The session still runs on the computer, which asks the phone
to hear or say each piece over the same socket
(`crates/jatayu-server/src/engine.rs`). On Android the engines are
`SpeechRecognizer.createOnDeviceSpeechRecognizer` and `TextToSpeech`'s offline
voices (`Speech.kt` in `crates/jatayu-phone/android`); on an iPhone,
`crates/jatayu-apple-speech`. See `docs/plans/platforms-and-builtin-speech.md`.

What differs from a session at the computer (`Service::voice_open_remote`):
the device needs the agent scope; nothing of the computer's desktop is offered
(the person is not at it); what is heard is never checked against the owner's
recorded voice; and a change asked for aloud is asked about rather than taken
as approved, as on a call.

On Android the app asks for the microphone the first time it is wanted
(`window.JatayuMic`, `MainActivity.kt`), and hands cpal the Java VM and the
application's Context at startup (`mobile::android_context`) -- without that
cpal panics opening the microphone. AAudio needs Android 8.0, which is the
app's minimum.

### Testing voice

```sh
. scripts/android-env.sh
JATAYU_BIN=... scripts/phone-test-vault.sh &          # a vault to pair with
# choose its models: a recogniser and a voice on this computer, and a model to
# answer (a stand-in that streams a fixed reply is enough), over the server's
# local socket with save_model_settings / set_model_key / save_agent_settings
node ui/scripts/phone/android-voice.mjs
```

`android-voice.mjs` starts a new conversation, taps the microphone (allowing
it if Android asks), and passes when the clip's words appear as what was said,
a reply comes back, and the voice bar goes through Speaking and back to
Listening. An emulator's microphone hears this machine only fitfully -- its
host-audio switch (`adb emu avd hostmicon`) lets a second or two through and
stops -- so a debug build takes the clip as its microphone's recording
(`voice/test_microphone.rs`); everything after the microphone is real. Nor
does the emulator's speaker reach this machine reliably, so whether the reply
is heard is a check for a real phone.

To give an emulator audio at all without touching this machine's speakers or
microphone: two PipeWire null sinks (`pactl load-module module-null-sink
sink_name=ky_emu_out`, and `ky_emu_in`), and the emulator started with
`PULSE_SINK=ky_emu_out PULSE_SOURCE=ky_emu_in.monitor ... -audio pulseaudio
-allow-host-audio`. The headless emulator (`-no-window`) is built without
PulseAudio, so for audio run the windowed one under `xvfb-run` with `-gpu
swiftshader_indirect`.

### Testing the phone's own speech

```sh
. scripts/android-env.sh
cd crates/jatayu-app/gen/android
./gradlew :tauri-plugin-jatayu-phone:connectedDebugAndroidTest
```

`SpeechDeviceTest.kt` has the phone say a sentence into a file and its own
recogniser read it back, so it needs no sound and no microphone, and the
headless emulator will do (a Google image: the engines are Google's). Let a
newly started emulator settle first. For its first few minutes it is busy
setting itself up, and the voice then answers later than `Speech.kt` waits.

## iOS

The same remote client, from the same crate and `ui/`: everything cfg(mobile),
`set_app_dirs`, the phone layout, and the checks above (WebKit is iOS's
engine). The device token is in the keychain (keyring's `apple-native`), not
a file as on Android. `gen/apple/` is the Xcode project, committed as
`gen/android/` is.

What is the iPhone's own:

- **Privacy texts**, in `crates/jatayu-app/Info.ios.plist`, which the iOS
  build merges in last: the local network (iOS refuses it quietly without a
  text), the microphone, and the camera that a file picker's "Take Photo"
  opens (an app with no text for it is killed). The build merges the Mac's
  `Info.plist` too, first, so the iPhone's microphone text wins over its
  "never leaves this Mac".
- **Edge to edge** (`mobile::edge_to_edge`): WKWebView insets its content by
  the safe area by itself, and the page pads itself with `env()` as well, so
  the page was 96 points short with a band of nothing under the bar of apps.
- **The audio session** (`audio::session`): iOS starts an app able to play
  and not to record, and cpal leaves the category to the app, so an engine
  takes PlayAndRecord while it runs.
- **The keyboard** is noticed from `visualViewport`, looked at again once it
  has finished sliding in; iOS scrolls the field into sight itself.
- **Long press**: WKWebView fires no `contextmenu`, so `lib/longpress.ts`
  raises one from a half-second hold.
- **The icon** is `icons/icon-ios.svg`, the tile alone and full bleed,
  flattened onto its midnight (iOS draws the corners; the App Store refuses
  alpha). `make icons` makes it, on a Mac. The launch screen is the same
  midnight.

### Building and running in the simulator

One-time, on a Mac:

- Xcode, then `sudo xcodebuild -license accept && sudo xcodebuild
  -runFirstLaunch` (until first launch has run, every `simctl` call waits on
  it), and a simulator runtime: `xcodebuild -downloadPlatform iOS` (8 GB).
- `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`, the Tauri CLI,
  XcodeGen and CocoaPods (`brew install xcodegen cocoapods`).
- `cargo tauri ios init` only to make `gen/apple` anew. It runs `brew reinstall
  libimobiledevice` when it thinks that is missing, which can relink
  Homebrew's OpenSSL; `brew link --force openssl@3` puts it back.

Then:

```sh
cd crates/jatayu-app
cargo tauri ios build --target aarch64-sim --features drive     # ~15 min first time
xcrun simctl boot "iPhone 17"
xcrun simctl install booted "gen/apple/build/arm64-sim/Jatayu.app"
SIMCTL_CHILD_JATAYU_DRIVE=$HOME/.cache/ky-drive.sock \
  xcrun simctl launch booted app.jatayu.Jatayu
```

A release build, not `--debug`: its build tree is a third the size (3 GB
against 10), and a debug Rust tree next to a release one has filled a disk.
The simulator shares this machine's network, so `scripts/phone-test-vault.sh`'s
link to `127.0.0.1:7397` works as it is.

**Driving it**: Playwright cannot reach WKWebView, so a build with `--features
drive` runs JavaScript sent over the socket `JATAYU_DRIVE` names (passed into
the simulator as `SIMCTL_CHILD_JATAYU_DRIVE`): `node ui/scripts/drive.mjs
'return document.title'`, or `import { drive }` from a script. The same works
for the Mac app. Screenshots: `xcrun simctl io booted screenshot shot.png`.
Two things that look like failures and are not: `xcrun simctl privacy booted
grant microphone app.jatayu.Jatayu` terminates the app, as iOS does when
a permission changes; and an app in the background is suspended, so nothing
sent to it is answered until it is in front again.

### Where it stands

Checked in the simulator (iPhone 17, iOS 26.3), paired over TLS with the test
vault served from the same Mac: pairing from the setup screen and the token in
the keychain; every app opening from the bar or More with no page errors and
nothing wider than the screen but the strips meant to scroll; long press;
the safe areas round the Dynamic Island and the home indicator; dark mode;
starting again goes straight back to the computer; back from the background,
the next call answers at once.

Not yet: hardware (an Apple developer account to install it), a spoken turn
(it needs a computer with speech models to pair with), a phone on the same
Wi-Fi rather than this machine's loopback (which is when iOS asks about the
local network), and signing for TestFlight.

The phone's own half on an iPhone was written on Linux, where no Swift for iOS
compiles. The plugin's Swift and the speech crate's are compiled by the iOS job
of `platforms.yml`, and have not been run. The three Screen Time extensions and
the entitlements have never been built: their first build on a Mac is the first
check they get, and Screen Time's parts need a real iPhone besides (below).

## App usage, the focus guard and health data

Three things only the phone itself can see or do, which the vault on the
computer then has like everything else:

- **App usage** -- which apps were in front, from when to when -- sent to
  Screen time as a device of its own: the phone's maker and model (or "An
  iPhone"), or the name set under Screen time → settings → This phone.
- **The focus guard** -- Screen time's limits enforced on the phone: an app
  out of time is covered by a screen that says why, as the browser extension
  does for websites.
- **Health data** -- Health Connect's on Android, HealthKit's on an iPhone --
  sent to Health as a source of the phone's own (Health → Sources → Connect
  Health Connect / Connect Apple Health).

`docs/plans/phone.md` is the contract. The plugin `crates/jatayu-phone`
(Kotlin in `android/`, Swift in `ios/`) reads and applies, and never talks to
the computer; the shell (`crates/jatayu-app/src/phone`) syncs over the
connection the app already holds -- 20 seconds after it starts, every ten
minutes while it runs, and whenever it comes back to the front. A closed app
sends nothing and loses nothing: Android keeps about ten days of usage
events, Health Connect's change tokens last 30 days, and HealthKit's anchors
and an iPhone's activity data stay on the phone. What was turned on, and
where usage and health reading had got to, is `phone.json` in the app's
private settings. Pairing with another computer starts both over for that
computer (a week of usage, 30 days of health data) -- once they are turned
on again: a new pairing turns app usage and Health off, since the person
agreed to send them somewhere else. If the computer deleted
the phone's Health source (or bound it to another device), the phone stops
sending, turns Health off and says so; turning Health on again binds a new
source and sends the last 30 days. A source paused on the computer is sent
nothing until it is resumed there, and the page says so (the next sync
somebody asks for -- Sync now, coming back to the app -- notices it resumed); turning Health off
on the phone pauses it there, so the computer does not report it as gone
quiet, and turning it on again resumes it. A renamed phone's usage goes
under the new name from the rename on; what was sent before stays under
the old one, and an empty name is the phone's own again.

### What each phone does

| | Android | iPhone |
|---|---|---|
| **App usage** | Rebuilt from `UsageStatsManager`'s events into runs of each app in front (never the launcher, System UI, the keyboard or the installer), under the label the launcher shows. An app in front for hours is sent whole: each read hands the next the start of whatever was still open. | iOS 26.4's `DeviceActivityData`, which says how long each app was used in an hour, not when: only hours that are over are sent, each hour's apps laid end to end from the top of the hour in bundle-id order, so the hour's total is the sum of its apps. Only with the data-access entitlement and grant -- see below. |
| **The guard** | A foreground service ("Focus guard is on") looks at the app in front once a second while the screen is on, counts this phone's use of each limit's **Apps**, and covers an app out of time with a screen saying what is limited and why, with "Start a 15-minute session" when the limit allows one. Starts again after a reboot, and after the app is swiped from Recents. Keeps the app's process from being frozen while the app is in the background (Home), so syncing goes on there; once the app is swiped away, the guard goes on but nothing syncs until the app is opened again. | Screen Time does it: each limit gets "Choose on this iPhone…" (Apple's picker; what is chosen is known to that iPhone only), and the system shields the choice at the limit's daily minutes, days and hours, through the `JatayuMonitor` extension, whether the app runs or not. Sessions are not enforced; at most 20 limits with a choice. |
| **Health** | Health Connect (part of Android from 14; the Play app on 9-13), read with a change token per record type, the last 30 days the first time. A record changed on the phone takes back what was sent for it and is sent again; a ride's or swim's distance is filed as cycling or swimming, not walking. | HealthKit, with an anchored query per type, the last 30 days the first time. |

A limit's **Apps** are package names on Android (`com.instagram.android`)
and bundle ids on an iPhone; the limits editor offers the ones Screen time
has seen. The browser extension enforces a limit's websites, Android its
apps, an iPhone its own choice -- each counting its own device's use.

### Permissions, and how they are granted

Turning a feature on asks for what it needs; the settings page shows what is
still missing, each a button to the system's page for it.

Android:

- **Usage access** (Settings → Apps → Special app access → Usage access):
  app usage, and the guard, which counts from the same events.
- **Display over other apps** (Special app access → Display over other
  apps): lets the guard bring its screen up over another app. A foreground
  service alone may not start an activity from the background; without this
  the guard posts a notification instead.
- **Notifications** (Android 13 and later, the system's dialog): the guard's
  ongoing notification.
- **Battery** (optional; the system's dialog, or App info → App battery
  usage → Unrestricted): keeps phones that stop background services hard
  from stopping the guard. From Android 12 it is also an exemption Android
  may want before it lets the guard back into the foreground when it starts
  it again by itself; refused, the guard stays off until the app is opened
  or the phone restarts.
- **Health Connect**: its own permission screen, opened when Health is
  turned on. Any one type allowed is enough to sync; what is not allowed is
  simply not read.
- **Android 15 and later, an APK installed from a file** (downloaded, or
  opened from Files) cannot be given usage access or display over other apps
  until App info → ⋮ → **Allow restricted settings** has been tapped -- the
  system's pages show the switch greyed out until then. An `adb install` is
  not restricted.

iPhone:

- **Screen Time** (FamilyControls, asked once by the system): the guard,
  and app usage. In a build with the data-access entitlement the same
  question asks for access to the data as well -- all or nothing, as far as
  anyone has reported -- and only one app on a phone can hold that at a
  time: granting it to another takes it from this one.
- **Health**: HealthKit's own sheet. iOS never tells an app what it was
  allowed to read, only that it asked; types refused simply read as empty.
  When a later version reads a kind of data the sheet has not offered yet,
  syncing goes on with the rest, and Health → Sources says there is more to
  choose.

### The iPhone build: entitlements and extensions

What an iPhone build needs beyond the app itself, all in `gen/apple`:

- **Entitlements**, kept by hand in
  `jatayu-app_iOS/jatayu-app_iOS.entitlements`: HealthKit with an empty
  `com.apple.developer.healthkit.access` (reading only). Screen Time's --
  `com.apple.developer.family-controls`,
  `com.apple.developer.family-controls.app-and-website-usage` and the App
  Group `group.app.jatayu.Jatayu` -- are **left out** until Apple grants
  "Family Controls (Distribution)" for `app.jatayu.Jatayu` and its three
  extensions (`.Monitor`, `.Shield`, `.ShieldAction`): without that grant no
  TestFlight or App Store build can carry them. Each extension still has
  them in its own folder's `.entitlements`.
- **Three extension targets** in `project.yml`, embedded in the app:
  `JatayuMonitor` (DeviceActivity's monitor: shields and clears the choices
  on schedule), `JatayuShield` (draws the shield: "Time's up" and the
  limit's name) and `JatayuShieldAction` (its button closes the app). The
  committed Xcode project does **not** have them, on purpose, until the grant
  above: so do not run `xcodegen generate` before it. Without
  `JatayuMonitor.appex` the plugin offers neither the guard nor app usage,
  and never asks Screen Time (`screenTimeInBuild` in `PhonePlugin.swift`).
  None has `_iOS` in its name: Tauri sets the app's bundle id and team on
  the first build configuration list whose name holds `_iOS`. Each
  extension's team comes from `APPLE_DEVELOPMENT_TEAM` in the build's
  environment.
- **The team**, `bundle.iOS.developmentTeam` in `tauri.conf.json`: without
  it the archive has no team, and Xcode's Organizer cannot upload it.
- **iOS 16** at least: `bundle.iOS.minimumSystemVersion` in
  `tauri.conf.json` and `deploymentTarget` in `project.yml`.
- **`Info.ios.plist`**, merged over the generated Info.plist: the privacy
  texts (Health's read *and* write text -- App Store Connect refuses a
  HealthKit app without the second, though nothing is written),
  `ITSAppUsesNonExemptEncryption` (false, so no build asks about export
  compliance), and `UIApplicationSceneManifest`. An app built with the iOS 27
  SDK that has not adopted scenes is killed at launch; tao adopts them for
  any manifest (`vendor/tao`, which also fixes the crash upstream's scene
  setup had), and `UIApplicationSupportsMultipleScenes` is false so an iPad
  opens one window, the only one the app makes.

`cargo tauri ios build` never runs XcodeGen, and the Xcode project
(`jatayu-app.xcodeproj/project.pbxproj`) is generated from `project.yml`.
Once the grant has come, put the Screen Time entitlements back and, on the
Mac:

```sh
cd crates/jatayu-app/gen/apple
xcodegen generate          # rewrites the pbxproj from project.yml
```

and commit the regenerated project with it.

**Building on a Mac with Xcode 27** needs Node 22.12 or later (the
interface's build) and rustup's `llvm-tools` (in `rust-toolchain.toml`;
swift-rs uses its `llvm-objcopy` to keep the Swift plugins' entry points
visible to the linker). After adding `llvm-tools` to a tree already built
without it, delete `target/aarch64-apple-ios/release/{build,.fingerprint}/`
for `tauri`, `tauri-plugin-*`, `jatayu-phone` and `jatayu-apple-speech`, so
their build scripts run again; not `cargo clean --target`, which takes the
whole of `target/` with it.

**To TestFlight.** The release workflow's `testflight` input builds, signs
and uploads it (see that job's comment for the secrets: an App Store Connect
key with the Admin role). By hand, on a Mac signed into Xcode with the
team's account:

```sh
cd crates/jatayu-app
cargo tauri ios build --target aarch64 --export-method app-store-connect
xcrun altool --upload-app -f gen/apple/build/arm64/Jatayu.ipa -t ios \
  --apiKey <key id> --apiIssuer <issuer id>
```

Raise `bundle.iOS.bundleVersion` before every upload: every
`1.0.0-alpha.N` is version 1.0.0 to App Store Connect. To try a build on a
phone first, `--export-method debugging`, then `xcrun devicectl device
install app --device <udid> gen/apple/build/arm64/Jatayu.ipa` (the phone
registered with the team, and in Developer Mode).

**App usage on an iPhone is the exception, not the rule.** Apple gives the
data-access entitlement's grant to App Store and TestFlight installs only on
iPhones in the EU signed into an EU Apple Account; development builds work
in every region "by using an Apple-provided provisioning profile" (whether
an ordinary development profile counts is not confirmed). The simulator is
no help with any of Screen Time: authorisation never completes there, the
picker lists no apps, and the extensions never run. HealthKit works in the
simulator; Screen Time needs a real iPhone.

### Testing it on the emulator

Pair with `scripts/phone-test-vault.sh`'s vault as above, then:

```sh
PKG=app.jatayu.Jatayu
APK=gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
adb install -r $APK

# What the settings pages would grant, without tapping through them:
adb shell appops set $PKG GET_USAGE_STATS allow       # usage access
adb shell appops set $PKG SYSTEM_ALERT_WINDOW allow   # display over other apps
adb shell pm grant $PKG android.permission.POST_NOTIFICATIONS

# A file install's restriction, to see it and lift it:
adb push $APK /data/local/tmp/jatayu.apk
adb shell pm install -r --package-source 4 /data/local/tmp/jatayu.apk
adb shell appops set $PKG ACCESS_RESTRICTED_SETTINGS allow   # "Allow restricted settings"
```

**Usage.** Turn on Screen time → settings → This phone → app usage, then use
some apps and come back:

```sh
adb shell monkey -p com.android.chrome -c android.intent.category.LAUNCHER 1
adb shell am start -W -n com.android.settings/.Settings
adb shell input keyevent KEYCODE_HOME
adb shell dumpsys usagestats | grep -E 'MOVE_TO_FOREGROUND|ACTIVITY_RESUMED' | tail
```

"Sync now" on the settings page (or leaving the app and coming back) sends
them; the test vault's Screen time then lists the emulator as a device with
Chrome and Settings in it, and a second sync adds no time for what was
already sent.

**The guard.** In the test vault's Screen time, add a limit with
`com.android.chrome` under Apps and no minutes a day (blocked); on the
phone turn the guard on, then open Chrome (`adb shell monkey -p
com.android.chrome -c android.intent.category.LAUNCHER 1`): within a second
the guard's screen covers it, and Close goes home. `adb shell dumpsys
activity services $PKG` shows the service running, `adb shell dumpsys
notification | grep -i 'focus guard'` its notification; after `adb reboot`,
or after swiping Jatayu out of Recents, both are back without the app being
opened, and Chrome is still covered. The guard never covers Settings, the
dialer and call screens, the emergency screens, the launchers, the
keyboard, System UI, the permission controllers and installers, or Jatayu
itself, whatever a limit says (`UsageReader.neverCovered`), so a limit on
one of those does nothing on the phone.

**Health Connect.** The Android 14 and later images have it built in. The
debug build can write a day of sample records itself (yesterday: hourly
steps, heart rate every five minutes, the night's sleep with stages, a
weight and a run); release builds have no such receiver. Seeding the same
day again replaces those records rather than adding copies, which is also
how to see a changed record taken back and sent again:

```sh
for p in WRITE_STEPS WRITE_HEART_RATE WRITE_SLEEP WRITE_WEIGHT WRITE_EXERCISE; do
  adb shell pm grant $PKG android.permission.health.$p
done
adb shell am broadcast -n $PKG/app.jatayu.phone.DebugSeedReceiver   # result data: inserted=N
```

(Google's Health Connect Toolbox works too: `adb install` its APK.) Then
Health → Sources → Connect Health Connect on the phone, allow what it asks,
and sync: a "Health Connect" source of the phone's own appears in the test
vault's Health with the readings. `adb logcat -s Jatayu` says "health
seed: N records written" for the seed.

`adb logcat -s Jatayu` shows the sync's own lines (they begin `phone:`),
among them each feature's failure as the settings page then words it.
