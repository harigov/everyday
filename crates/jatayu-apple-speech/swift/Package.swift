// swift-tools-version:5.9
//
// Apple's recogniser and voices behind a few C functions. Built and linked by
// `../build.rs` through swift-rs, which asks for the product by the package's
// name and, from Xcode 27, finds the exported functions by the target's: all
// three are called `JatayuSpeech`.
//
// Built for the oldest systems the app runs on. The recogniser needs macOS 26
// or iOS 26 and says so on anything older (`Recogniser.swift`).

import PackageDescription

let package = Package(
  name: "JatayuSpeech",
  platforms: [
    .macOS(.v12),
    .iOS(.v16),
  ],
  products: [
    .library(name: "JatayuSpeech", type: .static, targets: ["JatayuSpeech"])
  ],
  targets: [
    .target(name: "JatayuSpeech", path: "Sources")
  ]
)
