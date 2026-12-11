package app.jatayu.phone

import android.speech.SpeechRecognizer
import java.util.Locale

/*
 * The parts of the phone's own speech ([Speech]) that are plain data: audio
 * bytes in and out, how long each heard segment lasted, how a long text is
 * cut for the voice, how voices are named and ordered. None of it touches an
 * Android service, so it is tested on the JVM (SpeechCodecTest).
 */

/** What a WAV file held: 16-bit mono samples and their rate. */
class Wav(val sampleRate: Int, val samples: ShortArray)

/** One heard stretch of text, in milliseconds from the start of the audio. */
data class HeardSegment(val startMs: Long, val endMs: Long, val text: String)

/** What the engine says about a voice, with no Android type in it. */
data class VoiceInfo(
  val id: String,
  /** BCP-47, "en-US". */
  val language: String,
  val natural: Boolean,
  val isDefault: Boolean,
)

/** A voice as the shell is told of it. */
data class NamedVoice(val id: String, val name: String, val language: String, val natural: Boolean)

/** What the on-device recogniser knows of a language. */
enum class Pack { READY, DOWNLOAD, UNSUPPORTED }

object SpeechCodec {
  /** What the shell sends to be heard: 16 kHz mono, at most five minutes of it. */
  const val HEAR_RATE = 16_000
  const val HEAR_MAX_MS = 5 * 60 * 1000L

  /** The most words and phrases the recogniser is asked to lean towards. */
  const val BIASING_MAX = 100

  // ----- Samples -------------------------------------------------------------

  /** Little-endian 16-bit bytes to samples; an odd byte count is not audio. */
  fun samplesOf(bytes: ByteArray): ShortArray {
    require(bytes.size % 2 == 0) { "The audio is not whole 16-bit samples" }
    val out = ShortArray(bytes.size / 2)
    for (i in out.indices) {
      out[i] = ((bytes[2 * i].toInt() and 0xFF) or (bytes[2 * i + 1].toInt() shl 8)).toShort()
    }
    return out
  }

  fun bytesOf(samples: ShortArray): ByteArray {
    val out = ByteArray(samples.size * 2)
    for (i in samples.indices) {
      out[2 * i] = samples[i].toInt().toByte()
      out[2 * i + 1] = (samples[i].toInt() shr 8).toByte()
    }
    return out
  }

  /** How long `samples` samples last at `rate`, in milliseconds. */
  fun lengthMs(samples: Int, rate: Int): Long = samples * 1000L / rate

  // ----- WAV -----------------------------------------------------------------

  /**
   * Read a WAV file by walking its chunks: the format may sit after other
   * chunks (LIST, say), and an engine that streams to a file leaves the data
   * size at 0 or all ones, which means "to the end". 16-bit PCM and 32-bit
   * float (also 8, 24 and 32-bit integers, which cost little) are read; more
   * than one channel is averaged down to one.
   */
  fun parseWav(bytes: ByteArray): Wav {
    require(bytes.size >= 12 && tag(bytes, 0) == "RIFF" && tag(bytes, 8) == "WAVE") { "The voice did not make a WAV file" }
    var format = 0
    var channels = 0
    var rate = 0
    var bits = 0
    var at = 12
    while (at + 8 <= bytes.size) {
      val id = tag(bytes, at)
      val declared = u32(bytes, at + 4)
      val start = at + 8
      val room = (bytes.size - start).toLong()
      if (id == "fmt ") {
        require(declared >= 16 && room >= 16) { "The WAV file's format is cut short" }
        format = u16(bytes, start)
        channels = u16(bytes, start + 2)
        rate = u32(bytes, start + 4).toInt()
        bits = u16(bytes, start + 14)
        // WAVE_FORMAT_EXTENSIBLE keeps the real format in its sub-format.
        if (format == 0xFFFE && declared >= 26 && room >= 26) format = u16(bytes, start + 24)
      } else if (id == "data") {
        require(channels > 0 && rate > 0) { "The WAV file has no format before its audio" }
        val size = if (declared == 0L || declared > room) room else declared
        return Wav(rate, decode(bytes, start, size.toInt(), format, channels, bits))
      }
      val next = start.toLong() + declared + (declared and 1)
      if (next > bytes.size) break
      at = next.toInt()
    }
    throw IllegalArgumentException("The WAV file has no audio")
  }

  private fun decode(bytes: ByteArray, start: Int, size: Int, format: Int, channels: Int, bits: Int): ShortArray {
    val width = bits / 8
    require(width in 1..4 && bits % 8 == 0) { "The WAV file's samples are $bits bits wide" }
    val float = format == 3
    require(format == 1 || float) { "The WAV file's format ($format) is not PCM" }
    require(!float || width == 4 || width == 8) { "The WAV file's float samples are $bits bits wide" }
    val frame = width * channels
    val frames = size / frame
    val out = ShortArray(frames)
    for (f in 0 until frames) {
      var sum = 0.0
      for (c in 0 until channels) sum += sample(bytes, start + f * frame + c * width, width, float)
      out[f] = clip(sum / channels)
    }
    return out
  }

  /** One sample as a number in -1.0..1.0. */
  private fun sample(bytes: ByteArray, at: Int, width: Int, float: Boolean): Double {
    if (float) {
      var raw = 0L
      for (i in 0 until width) raw = raw or ((bytes[at + i].toLong() and 0xFF) shl (8 * i))
      return if (width == 4) java.lang.Float.intBitsToFloat(raw.toInt()).toDouble() else java.lang.Double.longBitsToDouble(raw)
    }
    if (width == 1) return ((bytes[at].toInt() and 0xFF) - 128) / 128.0
    // Signed, little-endian: the top byte carries the sign.
    var raw = 0L
    for (i in 0 until width - 1) raw = raw or ((bytes[at + i].toLong() and 0xFF) shl (8 * i))
    raw = raw or (bytes[at + width - 1].toLong() shl (8 * (width - 1)))
    return raw / (1L shl (8 * width - 1)).toDouble()
  }

  private fun clip(x: Double): Short {
    if (x.isNaN()) return 0
    val scaled = Math.round(x * 32768.0)
    return scaled.coerceIn(-32768L, 32767L).toInt().toShort()
  }

  private fun tag(bytes: ByteArray, at: Int): String = String(bytes, at, 4, Charsets.ISO_8859_1)
  private fun u16(b: ByteArray, at: Int): Int = (b[at].toInt() and 0xFF) or ((b[at + 1].toInt() and 0xFF) shl 8)
  private fun u32(b: ByteArray, at: Int): Long = u16(b, at).toLong() or (u16(b, at + 2).toLong() shl 16)

  // ----- What was heard ---------------------------------------------------------

  /**
   * Android says what was heard but not when. The stretch's length is shared
   * among the non-empty `texts`, in order and without gaps, in proportion to
   * how many characters each has: not where the words were, but a fair guess
   * that keeps them in order and inside the audio.
   */
  fun segments(texts: List<String>, lengthMs: Long): List<HeardSegment> {
    val said = texts.map { it.trim() }.filter { it.isNotEmpty() }
    if (said.isEmpty()) return emptyList()
    val total = said.sumOf { it.length }.toLong()
    var used = 0L
    var from = 0L
    return said.mapIndexed { i, text ->
      used += text.length
      val to = if (i == said.lastIndex) lengthMs else lengthMs * used / total
      HeardSegment(from, to, text).also { from = to }
    }
  }

  /** The words to lean towards: trimmed, no blanks or repeats, at most [BIASING_MAX]. */
  fun biasing(expect: List<String>): List<String> =
    expect.map { it.trim() }.filter { it.isNotEmpty() }.distinct().take(BIASING_MAX)

  /** Which sentence to tell the person for a recogniser's error code; null for "nothing said". */
  fun errorSentence(code: Int): String? = when (code) {
    SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> null
    SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE ->
      "The phone has not downloaded that language for on-device speech recognition yet"
    SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED -> "This phone cannot recognise that language on the device"
    SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "Jatayu needs the microphone permission before the phone will recognise speech"
    SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "The phone's speech recogniser is busy"
    SpeechRecognizer.ERROR_AUDIO -> "The phone's speech recogniser could not read the audio"
    SpeechRecognizer.ERROR_CLIENT -> "The phone's speech recogniser stopped early"
    SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT, SpeechRecognizer.ERROR_SERVER ->
      "The phone's speech recogniser wanted the network, which Jatayu does not let it use"
    SpeechRecognizer.ERROR_SERVER_DISCONNECTED -> "The phone's speech recogniser went away"
    SpeechRecognizer.ERROR_TOO_MANY_REQUESTS -> "The phone's speech recogniser is being asked too often"
    else -> "The phone's speech recogniser failed (error $code)"
  }

  /**
   * Whether the on-device recogniser has `language`, can fetch it, or cannot
   * do it at all. The tag must match as written (case aside); a bare
   * language ("en") also matches any region of it, since that is what the
   * person meant.
   */
  fun pack(language: String, installed: List<String>, pending: List<String>, supported: List<String>): Pack {
    if (matches(language, installed) || matches(language, pending)) return Pack.READY
    if (matches(language, supported)) return Pack.DOWNLOAD
    return Pack.UNSUPPORTED
  }

  private fun matches(language: String, tags: List<String>): Boolean {
    val want = language.replace('_', '-').lowercase(Locale.ROOT)
    val bare = !want.contains('-')
    return tags.any {
      val have = it.replace('_', '-').lowercase(Locale.ROOT)
      have == want || (bare && have.substringBefore('-') == want)
    }
  }

  // ----- Speaking ---------------------------------------------------------------

  /**
   * Cut `text` into pieces of at most `max` characters for an engine that
   * refuses longer: at the ends of sentences (and of lines) where it can,
   * otherwise at a space, otherwise anywhere. Joining the pieces with a
   * space gives the text back, bar the white space between sentences.
   */
  fun splitText(text: String, max: Int): List<String> {
    require(max > 0)
    val trimmed = text.trim()
    if (trimmed.isEmpty()) return emptyList()
    val pieces = mutableListOf<String>()
    var current = StringBuilder()
    fun flush() {
      if (current.isNotEmpty()) pieces.add(current.toString().trim())
      current = StringBuilder()
    }
    for (sentence in sentences(trimmed)) {
      if (sentence.length > max) {
        flush()
        pieces.addAll(breakLong(sentence, max))
      } else if (current.length + sentence.length > max) {
        flush()
        current.append(sentence)
      } else {
        current.append(sentence)
      }
    }
    flush()
    return pieces.filter { it.isNotEmpty() }
  }

  /** Sentences with the white space that followed each kept on it. */
  private fun sentences(text: String): List<String> {
    val out = mutableListOf<String>()
    var start = 0
    var i = 0
    while (i < text.length) {
      val c = text[i]
      val ends = c == '.' || c == '!' || c == '?' || c == '。' || c == '！' || c == '？' || c == '\n'
      if (ends) {
        var j = i + 1
        // Closing quotes and brackets and repeated marks belong to the sentence.
        while (j < text.length && (text[j] == '.' || text[j] == '!' || text[j] == '?' || text[j] == '"' || text[j] == ')' || text[j] == '”')) j++
        // A full stop inside a word or number ("3.5", "e.g.x") is not an end.
        if (c != '\n' && j < text.length && !text[j].isWhitespace()) {
          i = j
          continue
        }
        while (j < text.length && text[j].isWhitespace()) j++
        out.add(text.substring(start, j))
        start = j
        i = j
      } else {
        i++
      }
    }
    if (start < text.length) out.add(text.substring(start))
    return out
  }

  private fun breakLong(sentence: String, max: Int): List<String> {
    val out = mutableListOf<String>()
    var rest = sentence.trim()
    while (rest.length > max) {
      val space = rest.lastIndexOf(' ', max)
      val cut = if (space > 0) space else max
      out.add(rest.substring(0, cut).trim())
      rest = rest.substring(cut).trim()
    }
    if (rest.isNotEmpty()) out.add(rest)
    return out.filter { it.isNotEmpty() }
  }

  /** Several clips of one rate laid end to end. */
  fun join(clips: List<ShortArray>): ShortArray {
    val out = ShortArray(clips.sumOf { it.size })
    var at = 0
    for (clip in clips) {
      clip.copyInto(out, at)
      at += clip.size
    }
    return out
  }

  /**
   * The voices to offer: the engine's default first, then the rest by
   * language and then by id. Android's voices have no names a person could
   * read, so each is named for its language and, where a language has more
   * than one, a number in the order of its ids ("English (United States) 2").
   * The numbers are worked out before the default is moved to the front, so a
   * voice keeps its number whichever is the default.
   */
  fun nameVoices(voices: List<VoiceInfo>, display: (String) -> String): List<NamedVoice> {
    val ordered = voices.distinctBy { it.id }.sortedWith(compareBy({ it.language.lowercase(Locale.ROOT) }, { it.id }))
    val perLanguage = ordered.groupingBy { it.language.lowercase(Locale.ROOT) }.eachCount()
    val seen = HashMap<String, Int>()
    val named = ordered.map { v ->
      val key = v.language.lowercase(Locale.ROOT)
      val n = (seen[key] ?: 0) + 1
      seen[key] = n
      val base = display(v.language)
      NamedVoice(v.id, if ((perLanguage[key] ?: 1) > 1) "$base $n" else base, v.language, v.natural)
    }
    val first = voices.firstOrNull { it.isDefault }?.id
    return named.sortedBy { if (it.id == first) 0 else 1 } // stable: the rest keep their order
  }

  /** A language tag as a person reads it: "English (United States)". */
  fun languageName(tag: String, inLanguage: Locale = Locale.getDefault()): String {
    val locale = Locale.forLanguageTag(tag.replace('_', '-'))
    return locale.getDisplayName(inLanguage).ifBlank { tag }
  }
}
