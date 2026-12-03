// swift-tools-version:5.9
//
// The iPhone half of the `jatayu-phone` plugin, as a Swift package.
//
// tauri-plugin's build (`build.rs`, on a Mac only) copies Tauri's own Swift
// package to `../.tauri/tauri-api` and has swift-rs build this one and link
// it into the app's Rust library. It asks for it by the crate's name --
// `link_apple_library(CARGO_PKG_NAME, ...)`, which runs `swift build` and
// links `lib<name>.a` -- so the package, its library product and its one
// target are all called `jatayu-phone`. Renaming any of them breaks the link
// with nothing but "library not found".
//
// iOS 16 is the floor: FamilyControls' `.individual` authorisation, named
// ManagedSettings stores, the sleep stages and `HKWorkout.statistics(for:)`
// are all iOS 16. tauri-cli passes `bundle.iOS.minimumSystemVersion` from
// `tauri.conf.json` (16.0) to the build as `IPHONEOS_DEPLOYMENT_TARGET`, and
// that is what the Swift is compiled against. The macOS entry is never built
// (the plugin is iOS only) and is there so that SwiftPM, which resolves a
// package for the Mac it runs on, sees a floor no lower than Tauri's own.
//
// `Sources/GuardShared.swift` is also compiled into the Screen Time
// extensions (`crates/jatayu-app/gen/apple/project.yml`), which cannot link
// this package: it must not import Tauri.

import PackageDescription

let package = Package(
  name: "jatayu-phone",
  platforms: [
    .iOS(.v16),
    .macOS(.v13),
  ],
  products: [
    .library(
      name: "jatayu-phone",
      type: .static,
      targets: ["jatayu-phone"])
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "jatayu-phone",
      dependencies: [
        .byName(name: "Tauri")
      ],
      path: "Sources")
  ]
)
