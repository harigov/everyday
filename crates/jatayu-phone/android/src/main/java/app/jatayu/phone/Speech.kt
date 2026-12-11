package app.jatayu.phone

import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.speech.RecognitionListener
import android.speech.RecognitionSupport
import android.speech.RecognitionSupportCallback
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import java.io.IOException
import java.util.Locale
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/** Something to tell the person in words; `unsupported` when this phone cannot do it at all. */
class SpeechException(message: String, val unsupported: Boolean = false) : Exception(message)

/** How one go at hearing ended. */
private sealed class Heard {
  class Texts(val texts: List<String>) : Heard()
  class Failed(val code: Int) : Heard()
}

/**
 * The phone's own speech, so that what is said and heard never leaves it:
 * recognition by the on-device recogniser only (never
 * `createSpeechRecognizer`, which may send audio to a server) and voices
 * that work offline. Neither text nor audio is logged, and what is spoken is
 * written to a file only for as long as the engine takes to make it, in a
 * folder of ours, and deleted whatever happens.
 *
 * Recognisers must be made and called on the main thread and destroyed
 * after, so each go makes one, and one request is served at a time: a
 * second waits its turn (a recogniser answers one stretch of audio at a
 * time, and the text-to-speech engine is one object). One
 * [TextToSpeech] is made on first use and kept.
 */
class Speech(private val context: Context, private val scope: CoroutineScope) {
  private val hearing = Mutex()
  private val speaking = Mutex()
  private var engine: TextToSpeech? = null
  private var chosenVoice: String? = null
  private val said = ConcurrentHashMap<String, CompletableDeferred<Boolean>>()
  private val folder = File(context.cacheDir, "speech")

  init {
    // A file left by an app that was killed mid-sentence.
    scope.launch(Dispatchers.IO) { folder.listFiles()?.forEach { it.delete() } }
  }

  // ----- What this phone can do ----------------------------------------------------

  fun hearingReason(): String? = when {
    Build.VERSION.SDK_INT < 33 -> "needs Android 13"
    !SpeechRecognizer.isOnDeviceRecognitionAvailable(context) -> "this phone has no on-device speech recognition"
    else -> null
  }

  fun speakingReason(): String? {
    val engines = context.packageManager.queryIntentServices(Intent(TextToSpeech.Engine.INTENT_ACTION_TTS_SERVICE), 0)
    return if (engines.isEmpty()) "this phone has no speech engine" else null
  }

  private fun needHearing() {
    val reason = hearingReason() ?: return
    throw SpeechException("Speech recognition on the phone itself is not possible: $reason", unsupported = true)
  }

  // ----- Hearing ---------------------------------------------------------------------

  /**
   * Make sure the on-device recogniser has `language`'s pack (the phone's own
   * language when none is given): nothing to do when it is there or already
   * coming, a download started when it can be had, and words when it cannot.
   */
  @RequiresApi(33)
  suspend fun prepare(language: String?) {
    needHearing()
    val tag = language?.takeIf { it.isNotBlank() } ?: Locale.getDefault().toLanguageTag()
    val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
      .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
      .putExtra(RecognizerIntent.EXTRA_LANGUAGE, tag)
    val answer = CompletableDeferred<RecognitionSupport>()
    var recognizer: SpeechRecognizer? = null
    try {
      withContext(Dispatchers.Main) {
        val made = SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
        recognizer = made
        made.checkRecognitionSupport(
          intent,
          ContextCompat.getMainExecutor(context),
          object : RecognitionSupportCallback {
            override fun onSupportResult(support: RecognitionSupport) {
              answer.complete(support)
            }

            override fun onError(error: Int) {
              answer.completeExceptionally(
                SpeechException("The phone could not say which languages it recognises on the device (error $error)"),
              )
            }
          },
        )
      }
      val support = withTimeoutOrNull(PREPARE_TIMEOUT_MS) { answer.await() }
        ?: throw SpeechException("The phone's speech recogniser did not say which languages it has")
      when (SpeechCodec.pack(tag, support.installedOnDeviceLanguages, support.pendingOnDeviceLanguages, support.supportedOnDeviceLanguages)) {
        Pack.READY -> Unit
        Pack.DOWNLOAD -> {
          withContext(Dispatchers.Main) { recognizer?.triggerModelDownload(intent) }
          // The download is the recognition service's to carry on; stay
          // bound a moment so asking has certainly reached it.
          delay(DOWNLOAD_GRACE_MS)
        }
        Pack.UNSUPPORTED ->
          throw SpeechException("This phone cannot recognise ${SpeechCodec.languageName(tag)} on the device")
      }
    } finally {
      destroy(recognizer)
    }
  }

  /**
   * Recognise `samples` (16 kHz mono) on the device. Nothing said is an
   * empty list. A recogniser that is busy is tried again a couple of times.
   */
  @RequiresApi(33)
  suspend fun hear(samples: ShortArray, language: String?, expect: List<String>): List<HeardSegment> {
    needHearing()
    if (samples.isEmpty()) return emptyList()
    val length = SpeechCodec.lengthMs(samples.size, SpeechCodec.HEAR_RATE)
    if (length > SpeechCodec.HEAR_MAX_MS) throw SpeechException("That is more than five minutes of speech for the phone to hear at once")
    return hearing.withLock {
      var tries = 0
      var heard: Heard
      var again: Boolean
      do {
        heard = withTimeoutOrNull(length + ANSWER_GRACE_MS) { listen(samples, language, expect) }
          ?: throw SpeechException("The phone's speech recogniser did not answer in time")
        again = heard is Heard.Failed && heard.code == SpeechRecognizer.ERROR_RECOGNIZER_BUSY && tries < BUSY_TRIES
        if (again) {
          tries++
          delay(BUSY_WAIT_MS)
        }
      } while (again)
      when (val last = heard) {
        is Heard.Texts -> SpeechCodec.segments(last.texts, length)
        is Heard.Failed -> throw SpeechException(SpeechCodec.errorSentence(last.code) ?: "The phone's speech recogniser failed")
      }
    }
  }

  /**
   * One go: a recogniser made on the main thread, fed from a pipe by a
   * writer on another, listened to until the segmented session ends or it
   * fails, then destroyed. Cancelling it (the timeout) closes the pipe and
   * destroys the recogniser too.
   */
  @RequiresApi(33)
  private suspend fun listen(samples: ShortArray, language: String?, expect: List<String>): Heard {
    val finished = CompletableDeferred<Heard>()
    val texts = mutableListOf<String>()
    val listener = object : RecognitionListener {
      override fun onReadyForSpeech(params: Bundle?) = Unit
      override fun onBeginningOfSpeech() = Unit
      override fun onRmsChanged(rmsdB: Float) = Unit
      override fun onBufferReceived(buffer: ByteArray?) = Unit
      override fun onEndOfSpeech() = Unit
      override fun onPartialResults(partialResults: Bundle?) = Unit
      override fun onEvent(eventType: Int, params: Bundle?) = Unit

      override fun onSegmentResults(segmentResults: Bundle) {
        firstOf(segmentResults)?.let { texts.add(it) }
      }

      override fun onEndOfSegmentedSession() {
        finished.complete(Heard.Texts(texts.toList()))
      }

      // An engine that does not segment answers the whole stretch here.
      override fun onResults(results: Bundle?) {
        if (texts.isEmpty()) results?.let { firstOf(it) }?.let { texts.add(it) }
        finished.complete(Heard.Texts(texts.toList()))
      }

      override fun onError(error: Int) {
        // Nothing said is not a failure, and what was heard before it stands.
        if (SpeechCodec.errorSentence(error) == null) finished.complete(Heard.Texts(texts.toList()))
        else finished.complete(Heard.Failed(error))
      }
    }

    val pipe = ParcelFileDescriptor.createPipe()
    val read = pipe[0]
    val write = pipe[1]
    var recognizer: SpeechRecognizer? = null
    try {
      val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, false)
        .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        .putExtra(RecognizerIntent.EXTRA_ENABLE_FORMATTING, RecognizerIntent.FORMATTING_OPTIMIZE_QUALITY)
        .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE, read)
        .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_ENCODING, android.media.AudioFormat.ENCODING_PCM_16BIT)
        .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_SAMPLING_RATE, SpeechCodec.HEAR_RATE)
        .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_CHANNEL_COUNT, 1)
        // The extra's value names the audio source the session is segmented over.
        .putExtra(RecognizerIntent.EXTRA_SEGMENTED_SESSION, RecognizerIntent.EXTRA_AUDIO_SOURCE)
      language?.takeIf { it.isNotBlank() }?.let { intent.putExtra(RecognizerIntent.EXTRA_LANGUAGE, it) }
      val bias = SpeechCodec.biasing(expect)
      if (bias.isNotEmpty()) intent.putStringArrayListExtra(RecognizerIntent.EXTRA_BIASING_STRINGS, ArrayList(bias))

      withContext(Dispatchers.Main) {
        val made = SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
        recognizer = made
        made.setRecognitionListener(listener)
        made.startListening(intent)
      }
      scope.launch(Dispatchers.IO) {
        // The recogniser may stop reading early; the broken pipe that
        // follows is its answer, not ours to report.
        try {
          ParcelFileDescriptor.AutoCloseOutputStream(write).use { out ->
            val bytes = SpeechCodec.bytesOf(samples)
            var at = 0
            while (at < bytes.size) {
              val n = minOf(PIPE_CHUNK, bytes.size - at)
              out.write(bytes, at, n)
              at += n
            }
          }
        } catch (_: IOException) {
        }
      }
      return finished.await()
    } finally {
      destroy(recognizer)
      // Closing the read end first frees a writer still blocked on a full pipe.
      closeQuietly(read)
      closeQuietly(write)
    }
  }

  private fun firstOf(bundle: Bundle): String? =
    bundle.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()

  private suspend fun destroy(recognizer: SpeechRecognizer?) {
    if (recognizer == null) return
    withContext(NonCancellable + Dispatchers.Main) {
      try {
        recognizer.destroy()
      } catch (_: RuntimeException) {
      }
    }
  }

  private fun closeQuietly(fd: ParcelFileDescriptor) {
    try {
      fd.close()
    } catch (_: IOException) {
    }
  }

  // ----- Speaking ---------------------------------------------------------------------

  /** The voices that work offline, the engine's default first. */
  suspend fun voices(): List<NamedVoice> = speaking.withLock {
    val tts = engine()
    val default = tts.defaultVoice?.name
    val infos = (tts.voices ?: emptySet<Voice>()).filter { offline(it) }.map {
      VoiceInfo(it.name, it.locale.toLanguageTag(), it.quality >= Voice.QUALITY_HIGH, it.name == default)
    }
    SpeechCodec.nameVoices(infos) { SpeechCodec.languageName(it) }
  }

  /**
   * Speak `text` into samples instead of out loud. Text longer than the
   * engine accepts is cut at sentence ends and the audio joined.
   */
  suspend fun say(text: String, voice: String?, speed: Float): Pair<ShortArray, Int> = speaking.withLock {
    val pieces = SpeechCodec.splitText(text, TextToSpeech.getMaxSpeechInputLength())
    if (pieces.isEmpty()) throw SpeechException("There is nothing to say")
    val tts = engine()
    pickVoice(tts, voice)
    tts.setSpeechRate(speed.coerceIn(MIN_SPEED, MAX_SPEED))
    var rate = 0
    val clips = pieces.map { piece ->
      val wav = synthesize(tts, piece)
      if (rate != 0 && wav.sampleRate != rate) throw SpeechException("The voice changed its sound rate partway through")
      rate = wav.sampleRate
      wav.samples
    }
    Pair(SpeechCodec.join(clips), rate)
  }

  /**
   * The voice asked for if the engine still has it and it works offline,
   * otherwise the engine's default again (when an earlier call had changed
   * it).
   */
  private fun pickVoice(tts: TextToSpeech, id: String?) {
    val wanted = id?.takeIf { it.isNotBlank() }?.let { want -> tts.voices?.firstOrNull { it.name == want && offline(it) } }
    if (wanted != null) {
      if (chosenVoice != wanted.name) tts.setVoice(wanted)
      chosenVoice = wanted.name
    } else if (chosenVoice != null) {
      tts.defaultVoice?.let { tts.setVoice(it) }
      chosenVoice = null
    }
  }

  private fun offline(voice: Voice): Boolean =
    !voice.isNetworkConnectionRequired && !voice.features.contains(TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED)

  private suspend fun synthesize(tts: TextToSpeech, text: String): Wav {
    folder.mkdirs()
    val file = File.createTempFile("say", ".wav", folder)
    val id = UUID.randomUUID().toString()
    val done = CompletableDeferred<Boolean>()
    said[id] = done
    try {
      if (tts.synthesizeToFile(text, Bundle(), file, id) != TextToSpeech.SUCCESS) {
        throw SpeechException("The phone's speech engine would not speak that")
      }
      val ok = withTimeoutOrNull(SAY_BASE_MS + text.length * SAY_PER_CHAR_MS) { done.await() }
      if (ok == null) {
        // An engine that never answers is dropped and made again next time.
        withContext(Dispatchers.Main) { tts.shutdown() }
        engine = null
        chosenVoice = null
        throw SpeechException("The phone's speech engine did not answer in time")
      }
      if (!ok) throw SpeechException("The phone's speech engine failed to speak that")
      return try {
        SpeechCodec.parseWav(file.readBytes())
      } catch (e: IllegalArgumentException) {
        throw SpeechException(e.message ?: "The phone's speech engine made audio that could not be read")
      }
    } finally {
      said.remove(id)
      file.delete()
    }
  }

  /** The one engine, made on first use and waited for. Call with [speaking] held. */
  private suspend fun engine(): TextToSpeech {
    engine?.let { return it }
    val status = CompletableDeferred<Int>()
    val made = withContext(Dispatchers.Main) { TextToSpeech(context) { status.complete(it) } }
    if (withTimeoutOrNull(ENGINE_START_MS) { status.await() } != TextToSpeech.SUCCESS) {
      withContext(Dispatchers.Main) { made.shutdown() }
      throw SpeechException("The phone's speech engine did not start")
    }
    made.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
      override fun onStart(utteranceId: String?) = Unit

      override fun onDone(utteranceId: String?) {
        utteranceId?.let { said[it]?.complete(true) }
      }

      @Deprecated("Replaced by the version with an error code")
      override fun onError(utteranceId: String?) {
        utteranceId?.let { said[it]?.complete(false) }
      }

      override fun onError(utteranceId: String?, errorCode: Int) {
        utteranceId?.let { said[it]?.complete(false) }
      }
    })
    engine = made
    return made
  }

  companion object {
    private const val PIPE_CHUNK = 32 * 1024
    private const val ANSWER_GRACE_MS = 20_000L
    private const val BUSY_TRIES = 2
    private const val BUSY_WAIT_MS = 1_500L
    private const val PREPARE_TIMEOUT_MS = 15_000L
    private const val DOWNLOAD_GRACE_MS = 1_000L
    private const val ENGINE_START_MS = 15_000L
    private const val SAY_BASE_MS = 30_000L
    private const val SAY_PER_CHAR_MS = 100L
    private const val MIN_SPEED = 0.25f
    private const val MAX_SPEED = 4f
  }
}
