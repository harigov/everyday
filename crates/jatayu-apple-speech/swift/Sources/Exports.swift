// What Rust calls: `../../src/lib.rs` declares the same functions.
//
// Each answers through `done`, exactly once, on any thread: a line of JSON --
// `{"ok": ...}`, or `{"failed": "why", "unsupported": true|false}` -- and, for
// `jatayu_speech_say`, the samples. What is handed over is only there for the
// length of the call, both ways; each side copies what it keeps.

import Foundation

/// `context`, the JSON, samples, how many, and their rate.
public typealias Done =
  @convention(c) (
    UnsafeMutableRawPointer, UnsafePointer<CChar>, UnsafePointer<Int16>?, Int, UInt32
  ) -> Void

/// Something to tell the person; `unsupported` when this device cannot do it
/// at all.
struct Failure: Error {
  let message: String
  var unsupported = false
}

struct Availability: Encodable {
  let available: Bool
  let reason: String?

  static let yes = Availability(available: true, reason: nil)
  static func no(_ reason: String) -> Availability {
    Availability(available: false, reason: reason)
  }
}

struct Segment: Encodable {
  let startMs: Int
  let endMs: Int
  let text: String
}

private struct Status: Encodable {
  let hearing: Availability
  let speaking: Availability
}

private struct Nothing: Encodable {}
private struct Ok<Value: Encodable>: Encodable { let ok: Value }
private struct Failed: Encodable {
  let failed: String
  let unsupported: Bool
}

/// The way back to Rust for one call. Rust waits on it from any thread, and
/// nothing here reads `context`.
private struct Reply: @unchecked Sendable {
  let context: UnsafeMutableRawPointer
  let done: Done

  func ok(_ value: some Encodable) {
    send(Ok(ok: value), samples: [], rate: 0)
  }

  func ok(samples: [Int16], rate: UInt32) {
    send(Ok(ok: Nothing()), samples: samples, rate: rate)
  }

  func failed(_ error: Error) {
    let failure = error as? Failure
    let message = failure?.message ?? error.localizedDescription
    send(
      Failed(failed: message, unsupported: failure?.unsupported ?? false), samples: [], rate: 0)
  }

  private func send(_ answer: some Encodable, samples: [Int16], rate: UInt32) {
    let data = (try? JSONEncoder().encode(answer)) ?? Data(#"{"failed":"no answer"}"#.utf8)
    String(decoding: data, as: UTF8.self).withCString { json in
      samples.withUnsafeBufferPointer { buffer in
        done(context, json, buffer.baseAddress, buffer.count, rate)
      }
    }
  }
}

/// Answer with what `work` makes, or why it could not.
private func answer<Value: Encodable>(
  _ reply: Reply, _ work: @escaping @Sendable () async throws -> Value
) {
  Task.detached(priority: .userInitiated) {
    do {
      reply.ok(try await work())
    } catch {
      reply.failed(error)
    }
  }
}

private func text(_ pointer: UnsafePointer<CChar>?) -> String? {
  guard let text = pointer.map({ String(cString: $0) }), !text.isEmpty else { return nil }
  return text
}

@_cdecl("jatayu_speech_status")
public func jatayuSpeechStatus(_ context: UnsafeMutableRawPointer, _ done: @escaping Done) {
  Reply(context: context, done: done)
    .ok(Status(hearing: Hearing.availability, speaking: .yes))
}

@_cdecl("jatayu_speech_voices")
public func jatayuSpeechVoices(_ context: UnsafeMutableRawPointer, _ done: @escaping Done) {
  // Not on the caller's thread: the first look at the voices can take a
  // second.
  answer(Reply(context: context, done: done)) { Voices.all() }
}

@_cdecl("jatayu_speech_prepare")
public func jatayuSpeechPrepare(
  _ language: UnsafePointer<CChar>?, _ context: UnsafeMutableRawPointer, _ done: @escaping Done
) {
  let language = text(language)
  answer(Reply(context: context, done: done)) {
    try await Hearing.prepare(language: language)
    return Nothing()
  }
}

/// `samples` are 16 kHz mono; `expect` is a JSON list of words.
@_cdecl("jatayu_speech_hear")
public func jatayuSpeechHear(
  _ samples: UnsafePointer<Int16>?, _ count: Int, _ language: UnsafePointer<CChar>?,
  _ expect: UnsafePointer<CChar>?, _ context: UnsafeMutableRawPointer, _ done: @escaping Done
) {
  let samples = Array(UnsafeBufferPointer(start: samples, count: count))
  let language = text(language)
  let expect =
    text(expect).flatMap { try? JSONDecoder().decode([String].self, from: Data($0.utf8)) } ?? []
  answer(Reply(context: context, done: done)) {
    try await Hearing.hear(samples, language: language, expect: expect)
  }
}

@_cdecl("jatayu_speech_say")
public func jatayuSpeechSay(
  _ words: UnsafePointer<CChar>?, _ voice: UnsafePointer<CChar>?,
  _ context: UnsafeMutableRawPointer, _ done: @escaping Done
) {
  let reply = Reply(context: context, done: done)
  guard let words = text(words) else {
    return reply.failed(Failure(message: "There is nothing to say"))
  }
  Saying.start(words, voice: text(voice)) { result in
    switch result {
    case .success(let said): reply.ok(samples: said.samples, rate: said.rate)
    case .failure(let error): reply.failed(error)
    }
  }
}
