# Platforms, CI for every platform, and built-in speech

Three pieces, in this order, each its own
commit or few:

1. **CI compile checks** for macOS, Windows, iOS and Android, beside the
   Linux jobs in `check.yml`.
2. **Finishing the platform convention** ("Platforms: the convention" in
   `architecture-review.md`): code that differs by system lives in a module
   per system, picked once, with a fallback that says it is not there.
3. **Built-in speech**: the recogniser and voice that ship with macOS, iOS
   and Android as choices beside the local models and the providers, and a
   choice that can be overridden on one device.

## 1. CI

A workflow of its own, `platforms.yml`, on the same triggers as `check.yml`
(push to main, pull requests, by hand), so a Linux failure and a Mac one read
apart. Standard runners only.

| Job | Runner | Runs |
|---|---|---|
| macOS | `macos-26` | `cargo clippy --locked -p jatayu-app --all-targets -- -D warnings` (the desktop pulls `speech` and `decisions`: sherpa's `osx-arm64` archive, llama.cpp with Metal) |
| Windows | `windows-2025` | the same, with the release's static-CRT environment and sherpa's `win-x64-static-MT` archive |
| iOS | `macos-26` | clippy for `aarch64-apple-ios`: the build scripts compile the Swift (swift-rs) |
| Android | `ubuntu-24.04` | clippy for `aarch64-linux-android`, then Gradle compiles the plugin's Kotlin and runs its unit tests |
| Apple's recogniser and voices | `macos-26` | `cargo test -p jatayu-apple-speech`: links the Swift, says a sentence and hears it back |

Only the cargo registry is cached: four more `target` directories would push
`check.yml`'s out of GitHub's 10 GB. `make check` stays Linux; `docs/mobile.md`
says how to run the phone checks by hand.

## 2. The convention, finished

Each feature that differs by system has a module per system and picks one,
once (`use linux as platform;`), with a `none` that says it is not there. The
feature's own file has no `target_os` beyond that pick.

| Area | Modules |
|---|---|
| Desk actions | `desk/{linux,macos,none}` |
| Notifications | `notice/{linux,plugin}.rs` |
| Badge | `badge/{macos,windows,linux,none}.rs` |
| Hotkeys | `hotkey/{linux,macos,other}.rs` |
| Panel | `panel/{linux,none}.rs`, `panel/window/{linux,macos,windows,none}.rs` |
| Writing help, voice typing | `writing/{linux,macos,windows,none}.rs`, `voicetyping/` |
| Screen time | `screentime/{linux,none}.rs` |
| Saved device tokens | `remotes/{keyring,file}.rs` |
| Finding servers | `jatayu-server/src/discovery/{mdns,none}.rs` |
| Audio session | `audio/platform/{ios,none}.rs` |
| The phone's window | `mobile/{android,ios}.rs` |
| This device's own speech | `device_speech/{apple,android,none}.rs` |
| What a phone calls itself and says | `phone/platform/{android,ios}.rs` |
| The app lock's prompt | `jatayu-phone`: `ios/Sources/AppLock.swift`, `android/.../AppLock.kt` |

What stays: Cargo's target tables, one `#[cfg] mod` per platform module,
`cfg(desktop)`/`cfg(mobile)` on whole features, `cfg(unix)` on the inference
worker (Windows runs models in the service's own process), and
`cfg(any(os, test))` on helpers tested everywhere.

## 3. Built-in speech

### Choices

`TranscriberConfig::Builtin` and `SynthesiserConfig::Builtin { voice }` --
"built into this device". Only ever a device's own choice: the vault is opened
by many, so it refuses to keep one. On a device that has none they fail as a
local model fails in a build without `speech`: said, never silently swapped.

| | Recognising | Speaking |
|---|---|---|
| macOS 26, iOS 26 | `SpeechAnalyzer` with `SpeechTranscriber`, or `DictationTranscriber` on hardware that one does not run on | `AVSpeechSynthesizer` (any version the app runs on) |
| Android 13+ | on-device `SpeechRecognizer`, fed our audio (`EXTRA_AUDIO_SOURCE`) | `TextToSpeech.synthesizeToFile` (any version) |
| Windows, Linux, older systems | none | none |

All of it on the device. The recognisers that may send what they hear to Apple
or Google -- `SFSpeechRecognizer`, Android's ordinary `createSpeechRecognizer`
-- are not used, even where there is nothing else.

Both sides are audio in, words out, and words in, audio out, as every engine
here is.

### The seam

`jatayu_service::speech::builtin`: a `BuiltinSpeech` trait (`hearing`,
`speaking`, `voices`, `prepare`, `hear`, `say`) and the one implementation the
app hands over as it starts (`builtin::set`). One per process, since it is the
device's and not a vault's. The service never names a platform.

- **Apple**: `crates/jatayu-apple-speech`, a Swift package (`swift/`) that
  swift-rs compiles for macOS and iOS alike, called through `@_cdecl`
  functions that answer once each. It needs Xcode 26; an older one builds it
  with the voices and no recogniser. Swift's concurrency is in the system from
  macOS 12, which is why that is the app's minimum.
- **Android**: `Speech.kt` in the phone plugin, reached the way the plugin's
  health and usage readers are.

### Per device

`DeviceSpeech { speech, voice }`, kept in the app's per-computer settings
(`speech.json`, `jatayu-app/src/device_speech`) and never in the vault. Any
choice, not only the built-in one: a small laptop may use a provider where the
desktop runs a model. The card "On this Mac" (or iPhone, phone, computer) is
under the Speech and Voice cards in Settings → Models.

- **A vault in this process** is told it (`Service::set_device_speech`) and
  goes by it for everything: meetings, dictation, voice mode, Listen.
- **A vault on another computer** is told with each session the device opens
  there: `device` in the opening message of `/v1/voice`, `/v1/dictation` and
  `/v1/listen`.

A device cannot send the vault's audio or words anywhere the vault does not
already: a provider answers only with a key the vault holds, and a server at
an address of the device's choosing is refused.

### Asking the device

The session stays where the vault is -- where speech starts and ends, being
interrupted, pauses, pronunciations, what is kept -- so there is one
implementation of each. Only turning a stretch into words, or a sentence into
audio, is asked of the device that chose to do it itself, over the socket that
is already open (`jatayu-server/src/engine.rs`):

```
computer -> device  {"type":"engine","id":7,"hear":{"pcm":"…","language":"en","expect":["Siobhan"]}}
device -> computer  {"type":"engine","id":7,"heard":[{"startMs":0,"endMs":900,"text":"…"}]}
computer -> device  {"type":"engine","id":8,"say":{"text":"…","voice":null,"speed":1.0}}
device -> computer  {"type":"engine","id":8,"said":{"pcm":"…","sampleRate":22050}}
either answer may be {"type":"engine","id":7,"failed":"…"}
```

So audio crosses twice: up to be cut into stretches, and back to be heard. On
a tailnet that is some tens of milliseconds for a sentence, and it buys every
feature a voice session has, unchanged. A device that does not answer in 30
seconds is a failure like any engine's.

### Not done

- Windows has recognisers and voices too, older than the models Settings
  offers to download.
- Meetings recorded on one computer into a vault on another are still heard by
  the one with the vault.
