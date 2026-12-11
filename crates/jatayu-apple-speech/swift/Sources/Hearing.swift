// The recogniser macOS 26 and iOS 26 brought: SpeechAnalyzer, run on the
// device, with a model for each language that the system fetches and keeps.
//
// Not the older SFSpeechRecognizer on systems before that: for most languages
// it sends what it hears to Apple, and it hears a minute at most.

import Foundation

enum Hearing {
  #if os(macOS)
    private static let needed = "needs macOS 26"
  #else
    private static let needed = "needs iOS 26"
  #endif

  static var availability: Availability {
    #if compiler(>=6.2)
      guard #available(macOS 26.0, iOS 26.0, *) else { return .no(needed) }
      return Recogniser.isAvailable ? .yes : .no("Apple's recogniser does not run on this device")
    #else
      // The frameworks of Xcode 26 are what has it.
      return .no("this copy of Jatayu was built without Apple's recogniser")
    #endif
  }

  static func prepare(language: String?) async throws {
    #if compiler(>=6.2)
      if #available(macOS 26.0, iOS 26.0, *) {
        return try await Recogniser.prepare(language: language)
      }
    #endif
    throw Failure(message: needed, unsupported: true)
  }

  static func hear(
    _ samples: [Int16], language: String?, expect: [String]
  ) async throws -> [Segment] {
    #if compiler(>=6.2)
      if #available(macOS 26.0, iOS 26.0, *) {
        return try await Recogniser.hear(samples, language: language, expect: expect)
      }
    #endif
    throw Failure(message: needed, unsupported: true)
  }
}

#if compiler(>=6.2)
  import AVFoundation
  import Speech

  @available(macOS 26.0, iOS 26.0, *)
  private enum Recogniser {
    static var isAvailable: Bool { SpeechTranscriber.isAvailable }

    /// Fetch the language's model, unless the system has it.
    static func prepare(language: String?) async throws {
      try await install(for: make(language: language))
    }

    static func hear(
      _ samples: [Int16], language: String?, expect: [String]
    ) async throws -> [Segment] {
      if samples.isEmpty { return [] }
      let transcriber = try await make(language: language)
      try await install(for: transcriber)
      // The model stays in memory a while, for the next thing said.
      let analyzer = SpeechAnalyzer(
        modules: [transcriber],
        options: SpeechAnalyzer.Options(priority: .userInitiated, modelRetention: .lingering))
      if !expect.isEmpty {
        let context = AnalysisContext()
        context.contextualStrings[.general] = expect
        try await analyzer.setContext(context)
      }
      guard
        let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber])
      else { throw Failure(message: "Apple's recogniser takes no audio on this device") }
      let buffer = try audio(samples, as: format)

      async let segments = results(of: transcriber)
      let (stream, input) = AsyncStream.makeStream(of: AnalyzerInput.self)
      input.yield(AnalyzerInput(buffer: buffer))
      input.finish()
      if let end = try await analyzer.analyzeSequence(stream) {
        try await analyzer.finalizeAndFinish(through: end)
      } else {
        await analyzer.cancelAndFinishNow()
      }
      return try await segments
    }

    private static func results(of transcriber: SpeechTranscriber) async throws -> [Segment] {
      var segments: [Segment] = []
      for try await result in transcriber.results {
        let text = String(result.text.characters).trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { continue }
        // Where the words are, rather than the stretch they were looked for
        // in, which takes in the silence around them.
        let words = result.text.runs.compactMap { $0.audioTimeRange }
        let start = words.first?.start ?? result.range.start
        let end = words.last?.end ?? result.range.end
        segments.append(Segment(startMs: milliseconds(start), endMs: milliseconds(end), text: text))
      }
      return segments
    }

    private static func milliseconds(_ time: CMTime) -> Int {
      let seconds = time.seconds
      return seconds.isFinite ? max(0, Int(seconds * 1000)) : 0
    }

    private static func make(language: String?) async throws -> SpeechTranscriber {
      SpeechTranscriber(
        locale: try await locale(for: language), transcriptionOptions: [], reportingOptions: [],
        attributeOptions: [.audioTimeRange])
    }

    private static func install(for transcriber: SpeechTranscriber) async throws {
      if let request = try await AssetInventory.assetInstallationRequest(
        supporting: [transcriber])
      {
        try await request.downloadAndInstall()
      }
    }

    /// The recogniser's locale for `language`, "en" or "en-GB", or for the
    /// device's own. A language without a country is heard as it is spoken
    /// where the device is, when that is one the recogniser knows.
    private static func locale(for language: String?) async throws -> Locale {
      let wanted = language.map { Locale(identifier: $0) } ?? .current
      if wanted.region != nil,
        let same = await SpeechTranscriber.supportedLocale(equivalentTo: wanted)
      {
        return same
      }
      let code = wanted.language.languageCode
      let spoken = await SpeechTranscriber.supportedLocales.filter {
        $0.language.languageCode == code
      }
      let here = Locale.current.region
      if let found = spoken.first(where: { $0.region == here }) { return found }
      if let found = await SpeechTranscriber.supportedLocale(equivalentTo: wanted) { return found }
      if let found = spoken.first { return found }
      let name = Locale.current.localizedString(forIdentifier: wanted.identifier)
      throw Failure(
        message: "Apple's recogniser does not know \(name ?? wanted.identifier)",
        unsupported: true)
    }

    /// `samples`, 16 kHz mono, as the recogniser wants them.
    private static func audio(
      _ samples: [Int16], as format: AVAudioFormat
    ) throws -> AVAudioPCMBuffer {
      let broken = Failure(message: "The audio could not be made ready for Apple's recogniser")
      guard
        let ours = AVAudioFormat(
          commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: true),
        let buffer = AVAudioPCMBuffer(
          pcmFormat: ours, frameCapacity: AVAudioFrameCount(samples.count)),
        let channel = buffer.int16ChannelData?[0]
      else { throw broken }
      samples.withUnsafeBufferPointer { from in
        if let base = from.baseAddress { channel.update(from: base, count: samples.count) }
      }
      buffer.frameLength = AVAudioFrameCount(samples.count)
      if ours == format { return buffer }

      let length = Double(samples.count) * format.sampleRate / ours.sampleRate
      guard let converter = AVAudioConverter(from: ours, to: format),
        let converted = AVAudioPCMBuffer(
          pcmFormat: format, frameCapacity: AVAudioFrameCount(length.rounded(.up)) + 4096)
      else { throw broken }
      var given = false
      var problem: NSError?
      converter.convert(to: converted, error: &problem) { _, status in
        status.pointee = given ? .endOfStream : .haveData
        defer { given = true }
        return given ? nil : buffer
      }
      if let problem { throw problem }
      return converted
    }
  }
#endif
