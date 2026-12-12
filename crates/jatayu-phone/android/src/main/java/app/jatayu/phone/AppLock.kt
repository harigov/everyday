package app.jatayu.phone

import android.app.Activity
import android.app.Application
import android.app.KeyguardManager
import android.content.Context
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.WindowManager
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_WEAK
import androidx.biometric.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.Lifecycle
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import org.json.JSONObject

/**
 * How long the app has been off the screen, as plain numbers so that it can
 * be tested without a phone. Times are milliseconds on one clock the caller
 * chooses; only differences matter.
 */
class Away {
  /** When it left the front, while it is away. */
  private var since: Long? = null

  /** Time away that has come back and not been asked for yet. */
  private var kept = 0L

  /** The app left the front. A second leaving while already away does not move the start. */
  fun left(now: Long) {
    if (since == null) since = now
  }

  /** The app came back: what it was away joins what is kept. */
  fun back(now: Long) {
    val start = since ?: return
    kept += maxOf(0L, now - start)
    since = null
  }

  /**
   * Everything away since last asked, then forgotten. Still away, it counts
   * up to [now] and goes on from there, so that coming back later adds only
   * what has not been told.
   */
  fun take(now: Long): Long {
    var total = kept
    val start = since
    if (start != null) {
      total += maxOf(0L, now - start)
      since = now
    }
    kept = 0L
    return total
  }
}

/**
 * The app lock's native half on Android (docs/plans/app-lock.md): asking who
 * is holding the phone through `androidx.biometric`, knowing how long the
 * app was away, and keeping the recent-apps picture blank. It decides
 * nothing; the shell does (`jatayu-app/src/applock`).
 *
 * Everything that touches the prompt or the window runs on the main thread.
 *
 * The activity is watched here rather than through the plugin's `onStop` and
 * `onResume`, which Tauri calls for the whole process: late by most of a
 * second, and not at all when another screen of this app -- the focus guard's,
 * over an app that is out of time -- is up as this one goes away.
 *
 * On Android 9 and 10 the prompt, and on any version the credential screen
 * behind it, can be an activity of the system's, which stops ours: that is
 * counted as time away here, as the clock cannot tell it from the person
 * leaving. The shell forgets it (it asked, so it knows it was the prompt).
 */
class AppLock(private val activity: Activity) : Application.ActivityLifecycleCallbacks {
  private val context: Context = activity.applicationContext
  private val executor = ContextCompat.getMainExecutor(context)
  private val main = Handler(Looper.getMainLooper())

  /** One ask, answered exactly once. */
  private class Ask(val id: Long, val reason: String, val invoke: Invoke) {
    var prompt: BiometricPrompt? = null
    var answered = false
  }

  /** The ask in hand, waiting for the activity or showing. Main thread. */
  private var current: Ask? = null

  /** Whether it is waiting for the activity to be in front. Main thread. */
  private var waiting = false
  private var nextId = 0L

  private val clock = Any()
  private var watching = false
  private val away = Away()

  init {
    activity.application.registerActivityLifecycleCallbacks(this)
  }

  // ----- Status ----------------------------------------------------------------

  /** `{ method, reason }`: how the phone can ask, or why it cannot. */
  fun status(): JSObject {
    val (method, reason) = methodAndReason()
    val out = JSObject()
    out.put("method", method ?: JSONObject.NULL)
    out.put("reason", reason ?: JSONObject.NULL)
    return out
  }

  private fun methodAndReason(): Pair<String?, String?> {
    val keyguard = context.getSystemService(Context.KEYGUARD_SERVICE) as? KeyguardManager
    if (keyguard == null || !keyguard.isDeviceSecure) return Pair(null, NO_SCREEN_LOCK)
    val manager = BiometricManager.from(context)
    return when (manager.canAuthenticate(ALLOWED)) {
      BiometricManager.BIOMETRIC_SUCCESS ->
        Pair(if (manager.canAuthenticate(BIOMETRIC_WEAK) == BiometricManager.BIOMETRIC_SUCCESS) "biometrics" else "passcode", null)
      BiometricManager.BIOMETRIC_ERROR_NONE_ENROLLED -> Pair(null, NO_SCREEN_LOCK)
      else -> Pair(null, CANNOT_ASK)
    }
  }

  // ----- Asking ----------------------------------------------------------------

  /**
   * Asks the person. A prompt already up is ended, and its ask answers
   * "cancelled"; the new one waits until the system has taken it away, since
   * one library object serves the whole activity: asked at once, it ignores
   * the second prompt and gives it the first one's end as its answer.
   */
  fun ask(reason: String?, invoke: Invoke) {
    activity.runOnUiThread {
      val old = current
      old?.prompt?.cancelAuthentication()
      old?.let { answer(it, "cancelled", null) }
      val ask = Ask(++nextId, reason?.trim().takeUnless { it.isNullOrEmpty() } ?: "Open Jatayu", invoke)
      current = ask
      if (old?.prompt == null) showOrWait(ask)
      else main.postDelayed({ if (!ask.answered) showOrWait(ask) }, PROMPT_ENDS_MS)
    }
  }

  /** If the activity is not at least started, a fragment cannot be shown: it waits for [onActivityResumed]. */
  private fun showOrWait(ask: Ask) {
    val host = activity as? FragmentActivity
    if (host == null || host.isFinishing || host.isDestroyed) {
      answer(ask, "no", CANNOT_ASK)
    } else if (host.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
      show(ask)
    } else {
      waiting = true
    }
  }

  /** The activity is in front: shows an ask that was waiting for it. */
  override fun onActivityResumed(activity: Activity) {
    if (activity !== this.activity || !waiting) return
    waiting = false
    current?.takeIf { !it.answered }?.let { show(it) }
  }

  private fun show(ask: Ask) {
    val host = activity as? FragmentActivity
    if (host == null) {
      answer(ask, "no", CANNOT_ASK)
      return
    }
    val callback = object : BiometricPrompt.AuthenticationCallback() {
      override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
        answer(ask, "yes", null)
      }

      override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
        // A prompt that was ended has answered already; this is its echo.
        when (errorCode) {
          BiometricPrompt.ERROR_USER_CANCELED,
          BiometricPrompt.ERROR_NEGATIVE_BUTTON,
          BiometricPrompt.ERROR_CANCELED,
          BiometricPrompt.ERROR_TIMEOUT -> answer(ask, "cancelled", null)
          BiometricPrompt.ERROR_NO_DEVICE_CREDENTIAL -> answer(ask, "no", NO_SCREEN_LOCK)
          else -> answer(ask, "no", errString.toString().ifBlank { CANNOT_ASK })
        }
      }

      // One finger not recognised is not an end: the system lets them try again.
      override fun onAuthenticationFailed() {}
    }
    try {
      val prompt = BiometricPrompt(host, executor, callback)
      ask.prompt = prompt
      // No negative button: with the device credential allowed there must
      // not be one, and the passcode is the way out.
      val info = BiometricPrompt.PromptInfo.Builder()
        .setTitle("Jatayu")
        .setSubtitle(ask.reason)
        .setAllowedAuthenticators(ALLOWED)
        .setConfirmationRequired(false)
        .build()
      prompt.authenticate(info)
    } catch (e: Exception) {
      answer(ask, "no", e.message?.ifBlank { null } ?: CANNOT_ASK)
    }
  }

  /** Answers an ask once; any later word from its prompt is ignored. */
  private fun answer(ask: Ask, outcome: String, why: String?) {
    if (ask.answered) return
    ask.answered = true
    if (current?.id == ask.id) {
      current = null
      waiting = false
    }
    val out = JSObject()
    out.put("outcome", outcome)
    out.put("why", why ?: JSONObject.NULL)
    ask.invoke.resolve(out)
  }

  // ----- Away ------------------------------------------------------------------

  /** Starts or stops noting time away, and blanking the recent-apps picture. */
  fun watch(on: Boolean) {
    synchronized(clock) {
      if (!on) {
        away.back(SystemClock.elapsedRealtime())
        away.take(SystemClock.elapsedRealtime())
      }
      watching = on
    }
    activity.runOnUiThread {
      if (Build.VERSION.SDK_INT >= 33) {
        activity.setRecentsScreenshotEnabled(!on)
      } else if (on) {
        // Stops screenshots of the app as well, which is the price here.
        activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
      } else {
        activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
      }
    }
  }

  /** Off the screen. A change of configuration is not leaving. */
  override fun onActivityStopped(activity: Activity) {
    if (activity !== this.activity || activity.isChangingConfigurations) return
    synchronized(clock) {
      if (watching) away.left(SystemClock.elapsedRealtime())
    }
  }

  /** Back on the screen. */
  override fun onActivityStarted(activity: Activity) {
    if (activity !== this.activity) return
    synchronized(clock) { away.back(SystemClock.elapsedRealtime()) }
  }

  override fun onActivityDestroyed(activity: Activity) {
    if (activity === this.activity) activity.application.unregisterActivityLifecycleCallbacks(this)
  }

  override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
  override fun onActivityPaused(activity: Activity) {}
  override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}

  /** Milliseconds away since last asked, then forgotten. */
  fun takeAway(): Long = synchronized(clock) { away.take(SystemClock.elapsedRealtime()) }

  companion object {
    /**
     * Biometrics or the screen lock. This pair is what androidx.biometric
     * supports on every API level; the credential alone is not before 30.
     */
    private const val ALLOWED = BIOMETRIC_WEAK or DEVICE_CREDENTIAL

    /** Long enough for the system to take a prompt away and say so. */
    private const val PROMPT_ENDS_MS = 400L

    private const val NO_SCREEN_LOCK = "Set a screen lock on this phone first"
    private const val CANNOT_ASK = "This phone cannot ask who is holding it"
  }
}
