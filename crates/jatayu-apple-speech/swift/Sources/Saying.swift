// One stretch of text, said into samples rather than out loud.

import AVFoundation

struct Said: Sendable {
  let samples: [Int16]
  let rate: UInt32
}

/// Everything here happens on the main queue, where the synthesiser calls its
/// delegate, except the buffers, which may come from anywhere and are sent
/// there. It keeps itself alive until it has answered.
final class Saying: NSObject, AVSpeechSynthesizerDelegate, @unchecked Sendable {
  private let synthesizer = AVSpeechSynthesizer()
  private var samples: [Int16] = []
  private var rate: UInt32 = 0
  private var done: (@Sendable (Result<Said, Error>) -> Void)?
  private var own: Saying?

  static func start(
    _ text: String, voice: String?, done: @escaping @Sendable (Result<Said, Error>) -> Void
  ) {
    DispatchQueue.main.async {
      let saying = Saying()
      saying.done = done
      saying.own = saying
      saying.say(text, voice: voice)
    }
  }

  private func say(_ text: String, voice: String?) {
    synthesizer.delegate = self
    let utterance = AVSpeechUtterance(string: text)
    utterance.voice = Voices.named(voice)
    // A voice that goes silent on us must not keep somebody waiting for ever.
    let limit = 30 + Double(text.count) / 10
    DispatchQueue.main.asyncAfter(deadline: .now() + limit) { [weak self] in
      self?.finish(.failure(Failure(message: "The voice did not answer in time")))
    }
    synthesizer.write(utterance) { [weak self] buffer in
      guard let buffer = buffer as? AVAudioPCMBuffer else { return }
      let heard = mono(buffer)
      let rate = UInt32(buffer.format.sampleRate)
      DispatchQueue.main.async { self?.take(heard, rate: rate) }
    }
  }

  private func take(_ heard: [Int16], rate: UInt32) {
    guard !heard.isEmpty else {
      // An empty buffer is how the end is said.
      return end()
    }
    self.rate = rate
    samples += heard
  }

  func speechSynthesizer(
    _ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance
  ) {
    // For a voice that ends without the empty buffer. A moment later, for the
    // buffers still on their way here.
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in self?.end() }
  }

  func speechSynthesizer(
    _ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance
  ) {
    finish(.failure(Failure(message: "The voice stopped before it had finished")))
  }

  private func end() {
    if samples.isEmpty {
      finish(.failure(Failure(message: "The voice said nothing")))
    } else {
      finish(.success(Said(samples: samples, rate: rate)))
    }
  }

  private func finish(_ result: Result<Said, Error>) {
    guard let done else { return }
    self.done = nil
    done(result)
    // Let go of itself last, and not from inside one of its own callbacks.
    DispatchQueue.main.async { self.own = nil }
  }
}

/// A buffer's first channel as 16-bit samples: voices differ in which of the
/// three they make.
private func mono(_ buffer: AVAudioPCMBuffer) -> [Int16] {
  let count = Int(buffer.frameLength)
  let stride = buffer.stride
  guard count > 0 else { return [] }
  if let channel = buffer.floatChannelData?[0] {
    return (0..<count).map {
      let sample = channel[$0 * stride]
      return sample.isFinite ? Int16(max(-1, min(1, sample)) * 32767) : 0
    }
  }
  if let channel = buffer.int16ChannelData?[0] {
    return (0..<count).map { channel[$0 * stride] }
  }
  if let channel = buffer.int32ChannelData?[0] {
    return (0..<count).map { Int16(truncatingIfNeeded: channel[$0 * stride] >> 16) }
  }
  return []
}
