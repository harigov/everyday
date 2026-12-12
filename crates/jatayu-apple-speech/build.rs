//! Builds the Swift package in `swift/` and links it, for macOS and iOS.

/// The oldest systems the Swift is compiled for, the same as
/// `minimumSystemVersion` in `jatayu-app/tauri.conf.json`. macOS 12 is the
/// floor for a reason: it is the first that has Swift's concurrency runtime in
/// the system, where an older one would need a copy of it in the app.
#[cfg(target_os = "macos")]
const MACOS: &str = "12.0";
#[cfg(target_os = "macos")]
const IOS: &str = "16.0";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The target's system here, not this script's: a Mac builds for iOS too.
    #[cfg(target_os = "macos")]
    if matches!(std::env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("macos" | "ios")) {
        // Xcode's "Build Rust Code" phase (`cargo tauri ios build`) sets
        // SDKROOT to the iPhone's SDK, and `swift build` then compiles
        // Package.swift -- a macOS program -- against it and fails ("unable to
        // load standard library for target 'arm64-apple-macosx'"). swift-rs
        // passes `--sdk` itself, so it is not needed; tauri-utils' own
        // `link_apple_library` removes it the same way.
        // SAFETY: a build script's main thread, before any other is started.
        unsafe { std::env::remove_var("SDKROOT") };
        swift_rs::SwiftLinker::new(MACOS)
            .with_ios(IOS)
            .with_package("JatayuSpeech", "swift")
            .link();
    }
}
