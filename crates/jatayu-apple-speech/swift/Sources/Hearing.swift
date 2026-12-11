// The recognisers macOS 26 and iOS 26 brought, run on the device with a model
// for each language that the system fetches and keeps.
//
// Two of them: the newer, where the device can run it, and the one behind the
// keyboard's dictation where it cannot -- an Intel Mac, an older iPhone. Not
// SFSpeechRecognizer on systems before that: for most languages it sends what
// it hears to Apple, and it hears a minute at most.

import Foundation

enum Hearing {
  #if os(macOS)
    private static let needed = "needs macOS 26"
  #else
    private static let needed = "needs iOS 26"
  #endif

  /// Read once and kept: which recogniser a device runs does not change while
  /// the app does.
  static let availability: Availability = {
    #if compiler(>=6.2)
      guard #available(macOS 26.0, iOS 26.0, *) else { return .no(needed) }
      return Recogniser.hears() ? .yes : .no("Apple's recogniser does not run on this device")
    #else
      // The frameworks of Xcode 26 are what has it.
      return .no("this copy of Jatayu was built without Apple's recogniser")
    #endif
  }()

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
    case newer(SpeechTranscriber)
    case dictation(DictationTranscriber)

    /// Whether either runs here. The second has no such question of its own:
    /// one that knows no language is one that is not there, and that is only
    /// answered later, so this waits for it. Not on one of Swift's own
    /// threads, which must not wait: Rust asks, on one of its.
    static func hears() -> Bool {
      if SpeechTranscriber.isAvailable { return true }
      let answered = DispatchSemaphore(value: 0)
      let found = Found()
      Task.detached {
        found.languages = await DictationTranscriber.supportedLocales.count
        answered.signal()
      }
      return answered.wait(timeout: .now() + 5) == .success && found.languages > 0
    }

    private final class Found: @unchecked Sendable {
      var languages = 0
    }

    init(language: String?) async throws {
      if SpeechTranscriber.isAvailable {
        let locale = try await Self.locale(
          for: language, among: SpeechTranscriber.supportedLocales,
          same: { await SpeechTranscriber.supportedLocale(equivalentTo: $0) })
        self = .newer(
          SpeechTranscriber(
            locale: locale, transcriptionOptions: [], reportingOptions: [],
            attributeOptions: [.audioTimeRange]))
      } else {
        let locale = try await Self.locale(
          for: language, among: DictationTranscriber.supportedLocales,
          same: { await DictationTranscriber.supportedLocale(equivalentTo: $0) })
        self = .dictation(
          DictationTranscriber(
            locale: locale, contentHints: [], transcriptionOptions: [.punctuation],
            reportingOptions: [], attributeOptions: [.audioTimeRange]))
      }
    }

    private var module: any SpeechModule {
      switch self {
      case .newer(let transcriber): return transcriber
      case .dictation(let transcriber): return transcriber
      }
    }

    /// Fetch the language's model, unless the system has it.
    static func prepare(language: String?) async throws {
      try await Recogniser(language: language).install()
    }

    private func install() async throws {
      if let request = try await AssetInventory.assetInstallationRequest(supporting: [module]) {
        try await request.downloadAndInstall()
      }
    }

    static func hear(
      _ samples: [Int16], language: String?, expect: [String]
    ) async throws -> [Segment] {
      if samples.isEmpty { return [] }
      let recogniser = try await Recogniser(language: language)
      try await recogniser.install()
      // The model stays in memory a while, for the next thing said.
      let analyzer = SpeechAnalyzer(
        modules: [recogniser.module],
        options: SpeechAnalyzer.Options(priority: .userInitiated, modelRetention: .lingering))
      if !expect.isEmpty {
        let context = AnalysisContext()
        context.contextualStrings[.general] = expect
        try await analyzer.setContext(context)
      }
      guard
        let format = await SpeechAnalyzer.bestAvailableAudioFormat(
          compatibleWith: [recogniser.module])
      else { throw Failure(message: "Apple's recogniser takes no audio on this device") }
      let buffer = try audio(samples, as: format)

      async let segments = recogniser.segments()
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

    /// Everything heard, until the analyzer is finished.
    private func segments() async throws -> [Segment] {
      var segments: [Segment] = []
      func add(_ text: AttributedString, in range: CMTimeRange) {
        let words = String(text.characters).trimmingCharacters(in: .whitespacesAndNewlines)
        if words.isEmpty { return }
        // Where the words are, rather than the stretch they were looked for
        // in, which takes in the silence around them.
        let times = text.runs.compactMap { $0.audioTimeRange }
        let start = times.first?.start ?? range.start
        let end = times.last?.end ?? range.end
        segments.append(
          Segment(
            startMs: Self.milliseconds(start), endMs: Self.milliseconds(end), text: words))
      }
      switch self {
      case .newer(let transcriber):
        for try await result in transcriber.results { add(result.text, in: result.range) }
      case .dictation(let transcriber):
        for try await result in transcriber.results { add(result.text, in: result.range) }
      }
      return segments
    }

    private static func milliseconds(_ time: CMTime) -> Int {
      let seconds = time.seconds
      return seconds.isFinite ? max(0, Int(seconds * 1000)) : 0
    }

    /// The locale to hear `language` in -- "en" or "en-GB", the device's own
    /// when there is none -- `among` those a recogniser knows, `same` being
    /// its own idea of the one that matches. A language without a country is
    /// heard as it is spoken where the device is, when that is one of them.
    private static func locale(
      for language: String?, among known: [Locale], same: (Locale) async -> Locale?
    ) async throws -> Locale {
      let wanted = language.map { Locale(identifier: $0) } ?? .current
      if wanted.region != nil, let found = await same(wanted) { return found }
      let spoken = known.filter { $0.language.languageCode == wanted.language.languageCode }
      if let found = spoken.first(where: { $0.region == Locale.current.region }) { return found }
      if let found = await same(wanted) { return found }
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
