package app.jatayu.phone

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayOutputStream

/** The plain-data side of the phone's own speech ([SpeechCodec]). */
class SpeechCodecTest {
  // ----- Samples ----------------------------------------------------------------

  @Test
  fun samplesRoundTripThroughLittleEndianBytes() {
    val samples = shortArrayOf(0, 1, -1, Short.MAX_VALUE, Short.MIN_VALUE, 12_345, -23_456)
    val bytes = SpeechCodec.bytesOf(samples)
    assertEquals(samples.size * 2, bytes.size)
    assertArrayEquals(samples, SpeechCodec.samplesOf(bytes))
    // 0x0102 is 02 01 on the wire.
    assertArrayEquals(byteArrayOf(2, 1), SpeechCodec.bytesOf(shortArrayOf(0x0102)))
  }

  @Test
  fun oddBytesAreNotAudio() {
    try {
      SpeechCodec.samplesOf(ByteArray(3))
      fail("an odd byte count is not 16-bit audio")
    } catch (e: IllegalArgumentException) {
    }
  }

  @Test
  fun lengthInMilliseconds() {
    assertEquals(1_000L, SpeechCodec.lengthMs(16_000, 16_000))
    assertEquals(300_000L, SpeechCodec.lengthMs(16_000 * 300, 16_000))
  }

  // ----- WAV ---------------------------------------------------------------------

  private fun le(value: Long, bytes: Int): ByteArray = ByteArray(bytes) { (value shr (8 * it)).toByte() }

  private fun chunk(id: String, body: ByteArray): ByteArray =
    id.toByteArray(Charsets.ISO_8859_1) + le(body.size.toLong(), 4) + body + (if (body.size % 2 == 1) byteArrayOf(0) else byteArrayOf())

  private fun fmt(format: Int, channels: Int, rate: Int, bits: Int): ByteArray {
    val width = bits / 8
    return chunk(
      "fmt ",
      le(format.toLong(), 2) + le(channels.toLong(), 2) + le(rate.toLong(), 4) +
        le((rate * channels * width).toLong(), 4) + le((channels * width).toLong(), 2) + le(bits.toLong(), 2),
    )
  }

  private fun wav(vararg chunks: ByteArray): ByteArray {
    val body = ByteArrayOutputStream()
    body.write("WAVE".toByteArray())
    for (c in chunks) body.write(c)
    return "RIFF".toByteArray() + le(body.size().toLong(), 4) + body.toByteArray()
  }

  @Test
  fun readsMono16BitPcm() {
    val data = chunk("data", SpeechCodec.bytesOf(shortArrayOf(100, -200, 300)))
    val parsed = SpeechCodec.parseWav(wav(fmt(1, 1, 22_050, 16), data))
    assertEquals(22_050, parsed.sampleRate)
    assertArrayEquals(shortArrayOf(100, -200, 300), parsed.samples)
  }

  @Test
  fun skipsChunksBetweenTheFormatAndTheData() {
    val list = chunk("LIST", "INFOabc".toByteArray()) // odd length: padded
    val data = chunk("data", SpeechCodec.bytesOf(shortArrayOf(7, 8)))
    val parsed = SpeechCodec.parseWav(wav(list, fmt(1, 1, 16_000, 16), list, data))
    assertArrayEquals(shortArrayOf(7, 8), parsed.samples)
  }

  @Test
  fun stereoIsAveragedToMono() {
    val data = chunk("data", SpeechCodec.bytesOf(shortArrayOf(100, 300, -100, -300, 1000, 0)))
    val parsed = SpeechCodec.parseWav(wav(fmt(1, 2, 24_000, 16), data))
    assertArrayEquals(shortArrayOf(200, -200, 500), parsed.samples)
  }

  @Test
  fun floatSamplesAreScaled() {
    val body = ByteArrayOutputStream()
    for (f in floatArrayOf(0.5f, -0.5f, 1.5f, 0f)) body.write(le(java.lang.Float.floatToIntBits(f).toLong() and 0xFFFFFFFFL, 4))
    val parsed = SpeechCodec.parseWav(wav(fmt(3, 1, 24_000, 32), chunk("data", body.toByteArray())))
    // 1.5 is past full scale and is clipped, not wrapped.
    assertArrayEquals(shortArrayOf(16_384, -16_384, Short.MAX_VALUE, 0), parsed.samples)
  }

  @Test
  fun extensibleFormatUsesItsSubFormat() {
    val extension = le(22, 2) + le(16, 2) + le(4, 4) + le(1, 2) + ByteArray(14) // size, bits, mask, sub-format PCM
    val format = chunk(
      "fmt ",
      le(0xFFFE, 2) + le(1, 2) + le(16_000, 4) + le(32_000, 4) + le(2, 2) + le(16, 2) + extension,
    )
    val parsed = SpeechCodec.parseWav(wav(format, chunk("data", SpeechCodec.bytesOf(shortArrayOf(5, -5)))))
    assertArrayEquals(shortArrayOf(5, -5), parsed.samples)
  }

  @Test
  fun aStreamedFileWithNoDataSizeReadsToTheEnd() {
    val file = wav(fmt(1, 1, 16_000, 16), "data".toByteArray() + le(0xFFFFFFFFL, 4) + SpeechCodec.bytesOf(shortArrayOf(1, 2, 3)))
    assertArrayEquals(shortArrayOf(1, 2, 3), SpeechCodec.parseWav(file).samples)
    val zero = wav(fmt(1, 1, 16_000, 16), "data".toByteArray() + le(0, 4) + SpeechCodec.bytesOf(shortArrayOf(4, 5)))
    assertArrayEquals(shortArrayOf(4, 5), SpeechCodec.parseWav(zero).samples)
  }

  @Test
  fun anOddTrailingByteIsDropped() {
    val file = wav(fmt(1, 1, 16_000, 16), "data".toByteArray() + le(0xFFFFFFFFL, 4) + byteArrayOf(1, 0, 9))
    assertArrayEquals(shortArrayOf(1), SpeechCodec.parseWav(file).samples)
  }

  @Test
  fun notWavIsRefused() {
    for (bad in listOf(ByteArray(0), "RIFFxxxxWAVE".toByteArray(), "hello, this is not audio".toByteArray())) {
      try {
        SpeechCodec.parseWav(bad)
        fail("accepted something that is not a WAV with audio")
      } catch (e: IllegalArgumentException) {
      }
    }
    // Data before any format.
    try {
      SpeechCodec.parseWav(wav(chunk("data", ByteArray(4)), fmt(1, 1, 16_000, 16)))
      fail("accepted audio with no format before it")
    } catch (e: IllegalArgumentException) {
    }
  }

  // ----- What was heard -------------------------------------------------------------

  @Test
  fun oneResultFillsTheStretch() {
    assertEquals(listOf(HeardSegment(0, 5_000, "hello there")), SpeechCodec.segments(listOf(" hello there "), 5_000))
  }

  @Test
  fun severalResultsShareTheStretchByCharacters() {
    val parts = SpeechCodec.segments(listOf("aaaa", "", "bbbbbbbb", "cccc"), 16_000)
    assertEquals(
      listOf(HeardSegment(0, 4_000, "aaaa"), HeardSegment(4_000, 12_000, "bbbbbbbb"), HeardSegment(12_000, 16_000, "cccc")),
      parts,
    )
  }

  @Test
  fun segmentsAreContiguousAndEndWhereTheAudioDoes() {
    val parts = SpeechCodec.segments(listOf("one two", "three", "four five six", "seven"), 99_999)
    assertEquals(0L, parts.first().startMs)
    assertEquals(99_999L, parts.last().endMs)
    for ((a, b) in parts.zipWithNext()) assertEquals(a.endMs, b.startMs)
  }

  @Test
  fun nothingHeardIsNoSegments() {
    assertTrue(SpeechCodec.segments(emptyList(), 1_000).isEmpty())
    assertTrue(SpeechCodec.segments(listOf("", "  "), 1_000).isEmpty())
  }

  @Test
  fun biasingIsTrimmedUniqueAndCapped() {
    assertEquals(listOf("Jatayu", "Hari"), SpeechCodec.biasing(listOf(" Jatayu ", "", "Hari", "Jatayu")))
    assertEquals(100, SpeechCodec.biasing((1..250).map { "word$it" }).size)
  }

  @Test
  fun nothingSaidIsNotAnError() {
    assertNull(SpeechCodec.errorSentence(android.speech.SpeechRecognizer.ERROR_NO_MATCH))
    assertNull(SpeechCodec.errorSentence(android.speech.SpeechRecognizer.ERROR_SPEECH_TIMEOUT))
    for (code in listOf(
      android.speech.SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE,
      android.speech.SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED,
      android.speech.SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS,
      android.speech.SpeechRecognizer.ERROR_RECOGNIZER_BUSY,
      99,
    )) {
      val sentence = SpeechCodec.errorSentence(code)
      assertTrue("error $code needs a sentence", !sentence.isNullOrBlank())
    }
  }

  @Test
  fun languagePacks() {
    val installed = listOf("en-US")
    val pending = listOf("de-DE")
    val supported = listOf("en-US", "de-DE", "fr-FR", "hi-IN")
    assertEquals(Pack.READY, SpeechCodec.pack("en-US", installed, pending, supported))
    assertEquals(Pack.READY, SpeechCodec.pack("en_us", installed, pending, supported))
    assertEquals(Pack.READY, SpeechCodec.pack("en", installed, pending, supported))
    assertEquals(Pack.READY, SpeechCodec.pack("de-DE", installed, pending, supported))
    assertEquals(Pack.DOWNLOAD, SpeechCodec.pack("fr-FR", installed, pending, supported))
    assertEquals(Pack.DOWNLOAD, SpeechCodec.pack("hi", installed, pending, supported))
    // A region that is not offered is not stood in for by another.
    assertEquals(Pack.UNSUPPORTED, SpeechCodec.pack("en-GB", installed, pending, supported))
    assertEquals(Pack.UNSUPPORTED, SpeechCodec.pack("ja-JP", installed, pending, supported))
  }

  // ----- Speaking ------------------------------------------------------------------------

  @Test
  fun shortTextIsOnePiece() {
    assertEquals(listOf("Hello there. How are you?"), SpeechCodec.splitText("  Hello there. How are you?  ", 100))
    assertTrue(SpeechCodec.splitText("   ", 100).isEmpty())
  }

  @Test
  fun longTextIsCutAtSentenceEnds() {
    val text = "First one is here. Second one is here! Third one is here? Fourth one."
    val pieces = SpeechCodec.splitText(text, 40)
    assertEquals(listOf("First one is here. Second one is here!", "Third one is here? Fourth one."), pieces)
    for (p in pieces) assertTrue(p.length <= 40)
  }

  @Test
  fun aDecimalPointIsNotASentenceEnd() {
    val pieces = SpeechCodec.splitText("It costs 3.5 dollars today. Really.", 28)
    assertEquals(listOf("It costs 3.5 dollars today.", "Really."), pieces)
  }

  @Test
  fun aSentenceTooLongIsCutAtSpaces() {
    val sentence = (1..30).joinToString(" ") { "word$it" }
    val pieces = SpeechCodec.splitText(sentence, 50)
    for (p in pieces) assertTrue(p.length <= 50)
    assertEquals(sentence, pieces.joinToString(" "))
  }

  @Test
  fun aWordTooLongIsCutAnywhere() {
    val pieces = SpeechCodec.splitText("x".repeat(25), 10)
    assertEquals(listOf(10, 10, 5), pieces.map { it.length })
  }

  @Test
  fun everyPieceFitsAndNothingIsLost() {
    val text = (1..200).joinToString(" ") { "Sentence number $it goes on a little." }
    val pieces = SpeechCodec.splitText(text, 300)
    assertTrue(pieces.size > 1)
    for (p in pieces) assertTrue(p.length <= 300)
    assertEquals(text, pieces.joinToString(" "))
  }

  @Test
  fun clipsAreJoinedInOrder() {
    assertArrayEquals(shortArrayOf(1, 2, 3, 4), SpeechCodec.join(listOf(shortArrayOf(1, 2), shortArrayOf(), shortArrayOf(3, 4))))
  }

  private val name = { tag: String -> "<$tag>" }

  @Test
  fun voicesAreNumberedWithinALanguageAndOrderedByLanguageThenId() {
    val voices = listOf(
      VoiceInfo("en-us-x-c", "en-US", true, false),
      VoiceInfo("de-de-x-a", "de-DE", false, false),
      VoiceInfo("en-us-x-a", "en-US", false, false),
      VoiceInfo("en-gb-x-a", "en-GB", false, false),
    )
    assertEquals(
      listOf(
        NamedVoice("de-de-x-a", "<de-DE>", "de-DE", false),
        NamedVoice("en-gb-x-a", "<en-GB>", "en-GB", false),
        NamedVoice("en-us-x-a", "<en-US> 1", "en-US", false),
        NamedVoice("en-us-x-c", "<en-US> 2", "en-US", true),
      ),
      SpeechCodec.nameVoices(voices, name),
    )
  }

  @Test
  fun theDefaultVoiceComesFirstAndKeepsItsNumber() {
    val voices = listOf(
      VoiceInfo("en-us-x-a", "en-US", false, false),
      VoiceInfo("en-us-x-c", "en-US", true, true),
      VoiceInfo("de-de-x-a", "de-DE", false, false),
    )
    val named = SpeechCodec.nameVoices(voices, name)
    assertEquals(listOf("en-us-x-c", "de-de-x-a", "en-us-x-a"), named.map { it.id })
    assertEquals("<en-US> 2", named.first().name)
    assertEquals("<en-US> 1", named.last().name)
  }

  @Test
  fun noVoicesIsNoNames() {
    assertTrue(SpeechCodec.nameVoices(emptyList(), name).isEmpty())
  }

  @Test
  fun languageNamesAreReadable() {
    assertEquals("English (United States)", SpeechCodec.languageName("en-US", java.util.Locale.ENGLISH))
    assertEquals("English (United States)", SpeechCodec.languageName("en_US", java.util.Locale.ENGLISH))
  }
}
