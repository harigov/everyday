// The voices the system came with, and those the person downloaded in its
// settings.

import AVFoundation

struct VoiceInfo: Encodable {
  let id: String
  let name: String
  let language: String
  let natural: Bool
}

enum Voices {
  /// Every voice worth offering, the usual one first, then those of the
  /// person's own language, the better ones before the plain.
  static func all() -> [VoiceInfo] {
    let first = usual()?.identifier
    let own = language(of: Locale.preferredLanguages.first ?? "en")
    func rank(_ voice: AVSpeechSynthesisVoice) -> (Int, Int, String, Int, String) {
      (
        voice.identifier == first ? 0 : 1,
        language(of: voice.language) == own ? 0 : 1,
        voice.language, -voice.quality.rawValue, voice.name
      )
    }
    return AVSpeechSynthesisVoice.speechVoices().filter(offered)
      .sorted { rank($0) < rank($1) }
      .map {
        VoiceInfo(
          id: $0.identifier, name: $0.name, language: $0.language, natural: natural($0))
      }
  }

  /// The voice named `id`, or the usual one when there is none or it has been
  /// deleted since it was chosen.
  static func named(_ id: String?) -> AVSpeechSynthesisVoice? {
    id.flatMap { AVSpeechSynthesisVoice(identifier: $0) } ?? usual()
  }

  /// The best voice there is for the language the device is used in. The
  /// system's own answer is the plain one every device has, even when the
  /// person has downloaded a better; it is taken when nothing is better.
  private static func usual() -> AVSpeechSynthesisVoice? {
    let plain = AVSpeechSynthesisVoice(language: nil)
    let wanted = plain?.language ?? AVSpeechSynthesisVoice.currentLanguageCode()
    let better = AVSpeechSynthesisVoice.speechVoices()
      .filter { $0.language == wanted && natural($0) && offered($0) }
      .max { $0.quality.rawValue < $1.quality.rawValue }
    return better ?? plain
  }

  /// "Enhanced" and "Premium", as the system calls them.
  private static func natural(_ voice: AVSpeechSynthesisVoice) -> Bool {
    voice.quality != .default
  }

  /// Not the joke voices -- bells, a whisper, a choir -- and not a copy of
  /// somebody's own voice, which needs their permission to be used.
  private static func offered(_ voice: AVSpeechSynthesisVoice) -> Bool {
    if #available(macOS 14.0, iOS 17.0, *) {
      return voice.voiceTraits.isDisjoint(with: [.isNoveltyVoice, .isPersonalVoice])
    }
    return true
  }

  /// "en" of "en-GB".
  private static func language(of tag: String) -> Substring {
    tag.prefix { $0 != "-" && $0 != "_" }
  }
}
