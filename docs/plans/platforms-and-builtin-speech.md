# Platforms, CI for every platform, and built-in speech

Branch `platforms-builtin-speech`. Three pieces, in this order, each its own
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
| macOS | `macos-15` | `cargo clippy --locked -p jatayu-app --all-targets -- -D warnings` (the desktop pulls `speech` and `decisions`: sherpa's `osx-arm64` archive, llama.cpp with Metal), `CARGO_BUILD_JOBS=3` |
| Windows | `windows-2025` | `cargo check --locked -p jatayu-app --all-targets`, with the release's static-CRT environment and sherpa's `win-x64-static-MT` archive |
| iOS | `macos-15` | `cargo check --locked --target aarch64-apple-ios -p jatayu-app`, `IPHONEOS_DEPLOYMENT_TARGET=16.0`: the build scripts compile the Swift (swift-rs) |
| Android | `ubuntu-24.04` | NDK 28.2, `scripts/android-env.sh`, `cargo check --locked --target aarch64-linux-android -p jatayu-app`, then Gradle compiles the plugin's Kotlin |

Each caches `target` on its own key. `make check` stays Linux; `docs/mobile.md`
says how to run the phone checks by hand.

## 2. The convention, finished

Where the switching is today (jatayu-app has ~250 `target_os` lines in ~29
files) and what each becomes:

| Area | Today | Becomes |
|---|---|---|
| Desk actions (`desk/`) | `linux/`, `macos/` exist; every action switches again | `desk/mod.rs` picks one `platform` module once; `none` fallback |
| Notifications (`notice.rs`) | `notice/linux.rs`; `linux`/`not(linux)` in each function | `notice/{linux,plugin}.rs` behind one picker |
| Badge (`badge.rs`) | three systems inline | `badge/{macos,windows,linux,none}.rs` |
| Hotkeys (`hotkey.rs`) | portal mixed into the logic | `hotkey/{portal,shortcut}.rs` |
| Panel focus and placement (`panel/window.rs`, `overlay.rs`) | per-system arms | `panel/platform/{macos,windows,linux,none}.rs` |
| Writing help and voice typing | `wayland.rs` + a catch-all | one text-injection seam per system |
| Saved device tokens (`remotes.rs`) | keyring or `tokens.json` per function | `TokenStore`: keyring, file |
| Finding servers (`jatayu-server/discovery.rs`) | mDNS or stubs per function | `Discovery`: mDNS, none |
| Audio session (`audio/engine.rs`) | four `ios` arms | `audio/platform/{ios,other}.rs` |
| `unix` process and file modes (service, core, cli) | `unix`/`not(unix)` at call sites | small `sys` modules: unix, other |

What stays: Cargo's target tables, one `#[cfg] mod` per platform module,
`cfg(desktop)`/`cfg(mobile)` on whole features, and `cfg(any(os, test))` on
helpers tested everywhere.

## 3. Built-in speech

### Choices

`TranscriberConfig::Builtin` and `SynthesiserConfig::Builtin { voice }` --
"built into this device". On a machine that has none they fail as a local
model fails in a build without `speech`: said, never silently swapped.

| | Recognising | Speaking |
|---|---|---|
| macOS 26, iOS 26 | `SpeechAnalyzer` + `SpeechTranscriber` | `AVSpeechSynthesizer` |
| Android 13+ | on-device `SpeechRecognizer`, fed our audio (`EXTRA_AUDIO_SOURCE`) | `TextToSpeech.synthesizeToFile` |
| Windows, Linux, older systems | none | none |

Both sides are audio in, words out, and words in, audio out, as every engine
here is: one shape for the Mac (where the service uses them for everything
it hears and says) and the phones.

### The seam

`jatayu_service::speech::builtin`: a `BuiltinSpeech` trait (`hearing()`,
`speaking()`, `voices()`, `transcriber(language)`, `synthesiser(voice,
speed)`) that the app hands the service once at start
(`Service::set_builtin_speech`). The service's build functions route
`Builtin` to it. The service never names a platform.

The Swift is one package, `crates/jatayu-builtin-speech/apple`, compiled by
swift-rs for macOS and iOS alike and called through `@_cdecl` functions. The
Kotlin is in the phone plugin (`jatayu-phone/android`), reached the way the
plugin's health and usage readers are.

### Per device

A device can override the vault's recogniser and voice: `speech.json` in
the app's per-computer settings (`machine_config`), handed to the service
(`Service::set_device_speech`), which reads it over the vault's choice. The
Models page shows "On this device: the vault's choice / built in".

### Phones

The phone is a remote client: today it sends audio to `/v1/voice` and plays
the audio that comes back. With the built-in engines chosen on the phone, it
says so when the session opens (`hears`/`speaks`): it sends the words it
heard and is sent the words to say, and says them itself.
