package app.jatayu.phone

import android.Manifest
import android.os.Build
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.rule.GrantPermissionRule
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A phone, or an emulator, says a sentence and hears itself with [Speech].
 * Nothing is played and no microphone is opened. By hand, since it needs a
 * device; see "Testing the phone's own speech" in `docs/mobile.md`.
 */
@RunWith(AndroidJUnit4::class)
class SpeechDeviceTest {
  @get:Rule
  val microphone: GrantPermissionRule = GrantPermissionRule.grant(Manifest.permission.RECORD_AUDIO)

  private val context = InstrumentationRegistry.getInstrumentation().targetContext
  private val speech = Speech(context, CoroutineScope(SupervisorJob() + Dispatchers.IO))

  @Test
  fun itSaysASentenceInAVoiceOfItsOwn() = runBlocking {
    assertNull(speech.speakingReason())
    val voices = speech.voices()
    Log.i(TAG, "${voices.size} voices, the usual one ${voices.firstOrNull()}")
    assertTrue("no voices", voices.isNotEmpty())
    val (samples, rate) = speech.say(SENTENCE, null, 1f)
    val seconds = samples.size.toDouble() / rate
    Log.i(TAG, "said in $seconds s at $rate Hz")
    assertTrue("$seconds s", seconds in 1.0..10.0)
    assertTrue("silent", samples.any { it > 1000 })
    // Faster is shorter, and a voice that is gone is the usual one.
    val (faster, _) = speech.say(SENTENCE, "no-such-voice", 2f)
    assertTrue("${faster.size} of ${samples.size}", faster.size < samples.size * 3 / 4)
  }

  @Test
  fun itHearsWhatWasSaid() = runBlocking {
    Log.i(TAG, "hearing: ${speech.hearingReason() ?: "yes"}")
    assumeTrue(Build.VERSION.SDK_INT >= 33 && speech.hearingReason() == null)
    if (Build.VERSION.SDK_INT < 33) return@runBlocking
    speech.prepare("en-US")
    val (samples, rate) = speech.say(SENTENCE, null, 1f)
    val heard = eventually { speech.hear(at16k(samples, rate), "en-US", listOf("Paris")) }
    Log.i(TAG, "heard $heard")
    val words = heard.joinToString(" ") { it.text.lowercase() }
    assertTrue(words, "weather" in words && "paris" in words)
    // Silence is nothing said, and not a failure.
    assertEquals(emptyList<HeardSegment>(), speech.hear(ShortArray(32_000), "en-US", emptyList()))
  }

  /** The language's pack may still be arriving on a device that never had it. */
  private suspend fun eventually(hear: suspend () -> List<HeardSegment>): List<HeardSegment> {
    repeat(12) {
      try {
        return hear()
      } catch (e: SpeechException) {
        Log.i(TAG, "not yet: ${e.message}")
        delay(10_000)
      }
    }
    return hear()
  }

  private fun at16k(samples: ShortArray, rate: Int): ShortArray {
    val step = rate / 16_000.0
    return ShortArray((samples.size / step).toInt()) { i ->
      val at = i * step
      val k = at.toInt()
      val next = samples.getOrElse(k + 1) { 0 }
      (samples[k] * (1 - (at - k)) + next * (at - k)).toInt().toShort()
    }
  }

  companion object {
    private const val TAG = "SpeechDeviceTest"
    private const val SENTENCE = "The weather in Paris is lovely this morning."
  }
}
