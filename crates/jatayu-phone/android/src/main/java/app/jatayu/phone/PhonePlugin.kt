package app.jatayu.phone

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.result.ActivityResult
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.health.connect.client.HealthConnectClient
import app.tauri.PermissionState
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.lang.reflect.InvocationTargetException

/**
 * The phone's own half of Jatayu on Android, as a Tauri plugin: what
 * `crates/jatayu-phone/src/lib.rs` calls through `run_mobile_plugin`, each
 * command answering the camelCase JSON of the shapes there
 * (docs/plans/phone.md, "The plugin"):
 *
 * | command | does | answers |
 * |---|---|---|
 * | `status` | -- | `NativeStatus` |
 * | `request` | sends the person to the system's page or dialog for `kind` | `NativeStatus`, once back |
 * | `usageSince` | reads app usage since `sinceMs`, reaching back to `fromMs` ([UsageReader]) | `{runs, nowMs, openFromMs}` |
 * | `setGuard` | keeps the guard's orders, starts or stops [GuardService] | `NativeStatus` |
 * | `pickApps` | (iOS only) | rejected `unsupported` |
 * | `healthRead` | the next batch from Health Connect ([Health]) | `{batch, cursor, more}` |
 * | `healthCommit` | keeps a cursor | `{}` |
 * | `healthReset` | forgets where reading had got to | `{}` |
 * | `healthSeed` | debug builds: writes a day of sample records | `{inserted}` |
 * | `speechStatus` | whether the phone can recognise and speak on its own | `{hearing, speaking}`, each `{available, reason}` |
 * | `speechVoices` | the voices that work offline ([Speech]) | `{voices: [{id, name, language, natural}]}` |
 * | `speechPrepare` | fetches the on-device recogniser's language pack if missing | `{}` |
 * | `speechHear` | recognises 16 kHz mono audio on the phone | `{segments: [{startMs, endMs, text}]}` |
 * | `speechSay` | speaks text into samples | `{pcm, sampleRate}` |
 * | `lockStatus` | whether the phone can ask who holds it ([AppLock]) | `{method, reason}` |
 * | `lockAsk` | shows the system's prompt for `reason` | `{outcome, why}` |
 * | `lockWatch` | starts or stops noting time away and blanking the recent-apps picture, per `on` | `{}` |
 * | `lockAway` | milliseconds away since last asked, then forgotten | `{ms}` |
 *
 * No JavaScript calls it; the app shell does, from Rust. Commands arrive on
 * the main thread; anything slow (reading events, every Health Connect
 * call) goes to the plugin's own coroutine scope and answers from there.
 * The guard itself does not live here: it is a service that runs with or
 * without the app open, and this only hands it its orders.
 */
@TauriPlugin(
  permissions = [
    Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications"),
  ],
)
class PhonePlugin(private val activity: Activity) : Plugin(activity) {
  private val context: Context = activity.applicationContext
  private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
  private val usage = UsageReader(context)
  private val health = Health(context)
  private val speech = Speech(context, scope)
  private val appLock = AppLock(activity)

  /**
   * The app came to the front. If the guard should be running and is not
   * -- the app was force-stopped, which stops its services until it is
   * opened again -- this is the moment Android allows starting it.
   */
  override fun onResume() {
    super.onResume()
    if (!GuardService.running && GuardService.shouldRun(context)) GuardService.start(context)
  }

  // ----- Status ----------------------------------------------------------------

  @Command
  fun status(invoke: Invoke) {
    answerStatus(invoke)
  }

  /**
   * Answer with `NativeStatus`, worked out off the main thread (whether
   * Health Connect granted any of the types read is a call to it). With
   * `guard`, first wait a moment for the guard's service to be running (or
   * stopped), since it starts and stops a little after being asked.
   */
  private fun answerStatus(invoke: Invoke, guard: Boolean? = null) {
    scope.launch {
      try {
        if (guard != null) {
          val until = System.currentTimeMillis() + GUARD_WAIT_MS
          while (GuardService.running != guard && System.currentTimeMillis() < until) delay(50)
        }
        invoke.resolve(statusJson())
      } catch (e: Exception) {
        invoke.reject("Could not tell what this phone allows: ${describe(e)}")
      }
    }
  }

  /**
   * `NativeStatus`. `guardMissing` names battery last when the app is not
   * left out of battery optimisation: optional (the shell never counts it
   * against `permitted`, nor asks for it when the guard is turned on), but
   * the settings page offers it, since without it Android may stop the
   * guard and, from Android 12, not let it start again in the background.
   * Health Connect's own trouble goes in `healthNote`, not `note`, so that
   * it is shown with Health and not over Screen time.
   */
  private suspend fun statusJson(): JSObject {
    val usagePermitted = usage.hasAccess()
    val missing = JSArray()
    if (!usagePermitted) missing.put(USAGE_ACCESS)
    if (!Settings.canDrawOverlays(context)) missing.put(OVERLAY)
    if (!notificationsAllowed()) missing.put(NOTIFICATIONS)
    if (!batteryExempt()) missing.put(BATTERY)
    val store = GuardStore(context)
    val sdk = health.sdkStatus()
    val healthAvailable = sdk == HealthConnectClient.SDK_AVAILABLE
    val out = JSObject()
      .put("platform", "android")
      .put("usageAvailable", true)
      .put("usagePermitted", usagePermitted)
      .put("guardAvailable", true)
      .put("guardMissing", missing)
      .put("guardRunning", GuardService.running)
      .put("guardLimits", if (store.enabled) store.enforced().size else 0)
      .put("picked", JSObject())
      .put("healthAvailable", healthAvailable)
      .put("healthPermitted", healthAvailable && health.permitted())
    health.note(sdk)?.let { out.put("healthNote", it) }
    return out
  }

  private fun notificationsAllowed(): Boolean = NotificationManagerCompat.from(context).areNotificationsEnabled()

  /** The app is left out of battery optimisation. */
  private fun batteryExempt(): Boolean {
    val power = context.getSystemService(Context.POWER_SERVICE) as PowerManager
    return power.isIgnoringBatteryOptimizations(context.packageName)
  }

  // ----- Asking for permissions -------------------------------------------------

  @Command
  fun request(invoke: Invoke) {
    when (val kind = args(invoke).getString("kind", "") ?: "") {
      USAGE_ACCESS -> openForResult(
        invoke,
        Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS, packageUri()),
        // The page for this app alone is there from Android 10.
        Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS),
      )
      OVERLAY -> openForResult(
        invoke,
        // From Android 11 this opens the list of apps whatever it is given.
        Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, packageUri()),
        Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION),
      )
      NOTIFICATIONS -> requestNotifications(invoke)
      BATTERY -> requestBattery(invoke)
      HEALTH -> requestHealth(invoke)
      FAMILY_CONTROLS -> invoke.reject("Screen Time authorisation is an iPhone's", UNSUPPORTED)
      else -> invoke.reject("Nothing to ask for under \"$kind\"")
    }
  }

  /**
   * Open a system page and answer with the status once the person is back.
   * `fallback` is tried when the phone has no such page (an older Android,
   * a maker that left it out); with neither, the status is answered now.
   */
  private fun openForResult(invoke: Invoke, intent: Intent, fallback: Intent?) {
    activity.runOnUiThread {
      try {
        startActivityForResult(invoke, intent, "returned")
      } catch (e: ActivityNotFoundException) {
        try {
          if (fallback != null) startActivityForResult(invoke, fallback, "returned") else answerStatus(invoke)
        } catch (e2: ActivityNotFoundException) {
          answerStatus(invoke)
        }
      }
    }
  }

  @ActivityCallback
  fun returned(invoke: Invoke, result: ActivityResult) {
    answerStatus(invoke)
  }

  /**
   * Android 13 and later ask; once the person has refused for good, or
   * before 13 when notifications were turned off by hand, the app's own
   * notification settings are the only way.
   */
  private fun requestNotifications(invoke: Invoke) {
    if (notificationsAllowed()) {
      answerStatus(invoke)
      return
    }
    val askable = Build.VERSION.SDK_INT >= 33 &&
      ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
      PackageManager.PERMISSION_GRANTED &&
      getPermissionState(NOTIFICATIONS) != PermissionState.DENIED
    if (askable) {
      requestPermissionForAlias(NOTIFICATIONS, invoke, "notificationsAnswered")
    } else {
      openForResult(
        invoke,
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName),
        null,
      )
    }
  }

  @PermissionCallback
  fun notificationsAnswered(invoke: Invoke) {
    answerStatus(invoke)
  }

  private fun requestBattery(invoke: Invoke) {
    if (batteryExempt()) {
      answerStatus(invoke)
      return
    }
    openForResult(
      invoke,
      Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, packageUri()),
      Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
    )
  }

  /**
   * Health Connect's permission sheet when it is there; its Play Store page
   * when it needs installing or updating; otherwise just the status, whose
   * `healthNote` says why.
   */
  private fun requestHealth(invoke: Invoke) {
    when (health.sdkStatus()) {
      HealthConnectClient.SDK_AVAILABLE -> activity.runOnUiThread {
        try {
          startActivityForResult(invoke, health.requestIntent(), "returned")
        } catch (e: RuntimeException) {
          invoke.reject("Health Connect would not ask: ${describe(e)}")
        }
      }
      HealthConnectClient.SDK_UNAVAILABLE_PROVIDER_UPDATE_REQUIRED ->
        openForResult(invoke, health.storeIntent(), health.storeWebIntent())
      else -> answerStatus(invoke)
    }
  }

  private fun packageUri(): Uri = Uri.parse("package:" + context.packageName)

  // ----- App usage ---------------------------------------------------------------

  /**
   * The runs since `sinceMs`. Read from an hour before it, for a run already
   * going then, or from `fromMs` if that is earlier: what the last read
   * answered as `openFromMs`, when the earliest run still open at its `nowMs`
   * began, which the shell keeps beside its cursor. A run open at `sinceMs`
   * thus comes back whole however long it has lasted, as the contract says.
   */
  @Command
  fun usageSince(invoke: Invoke) {
    val args = args(invoke)
    val since = args.optLong("sinceMs", 0)
    val carried = if (args.isNull("fromMs")) null else args.optLong("fromMs", Long.MAX_VALUE)
    scope.launch {
      try {
        if (!usage.hasAccess()) {
          invoke.reject("Usage access is off for Jatayu: turn it on in Settings → Usage access")
          return@launch
        }
        val now = System.currentTimeMillis()
        val from = Usage.readFrom(minOf(since, now) - HOUR_MS, carried, now)
        val skip = usage.notCounted()
        val read = usage.read(from, now)
        val runs = JSONArray()
        for (run in read.runs) {
          if (run.end <= since || run.app in skip) continue
          runs.put(
            JSONObject()
              .put("app", run.app)
              .put("name", usage.label(run.app))
              .put("startMs", run.start)
              .put("endMs", run.end),
          )
        }
        val openFrom = read.openFrom { it !in skip }
        invoke.resolve(
          JSObject()
            .put("runs", runs)
            .put("nowMs", now)
            .put("openFromMs", openFrom ?: JSONObject.NULL),
        )
      } catch (e: Exception) {
        invoke.reject("Reading app usage failed: ${describe(e)}")
      }
    }
  }

  // ----- The focus guard -----------------------------------------------------------

  /**
   * Keep the guard's orders and start or stop its service to match. The
   * limits are kept exactly as handed over (`SiteLimit[]`); the guard reads
   * what it needs from them each time.
   */
  @Command
  fun setGuard(invoke: Invoke) {
    val args = args(invoke)
    val enabled = args.optBoolean("enabled", false)
    val limits = args.optJSONArray("limits") ?: JSONArray()
    GuardStore(context).save(enabled, limits)
    val wanted = GuardService.shouldRun(context)
    if (wanted && !GuardService.running) {
      GuardService.start(context)
    } else if (!wanted && GuardService.running) {
      GuardService.stop(context)
    }
    // Already running and still wanted: it hears of the new limits through
    // the store's change listener.
    answerStatus(invoke, guard = wanted)
  }

  @Command
  fun pickApps(invoke: Invoke) {
    invoke.reject("On Android a limit names its apps itself", UNSUPPORTED)
  }

  // ----- Health Connect ----------------------------------------------------------

  @Command
  fun healthRead(invoke: Invoke) {
    scope.launch {
      try {
        invoke.resolve(JSObject.fromJSONObject(health.read()))
      } catch (e: HealthError) {
        invoke.reject(e.message, if (e.unsupported) UNSUPPORTED else null)
      } catch (e: SecurityException) {
        invoke.reject("Health Connect did not allow reading: ${describe(e)}")
      } catch (e: Exception) {
        invoke.reject("Reading Health Connect failed: ${describe(e)}")
      }
    }
  }

  @Command
  fun healthCommit(invoke: Invoke) {
    val cursor = args(invoke).getString("cursor", null)
    if (cursor.isNullOrEmpty()) {
      invoke.reject("There is no cursor to commit")
      return
    }
    scope.launch {
      try {
        health.commit(cursor)
        invoke.resolve(JSObject())
      } catch (e: Exception) {
        invoke.reject(describe(e))
      }
    }
  }

  @Command
  fun healthReset(invoke: Invoke) {
    scope.launch {
      try {
        health.reset()
        invoke.resolve(JSObject())
      } catch (e: Exception) {
        invoke.reject("Could not start health reading over: ${describe(e)}")
      }
    }
  }

  /**
   * Debug builds: put a day of plausible records into Health Connect, so
   * that reading can be tried on an emulator, whose Health Connect starts
   * empty. Asks for the write permissions first if they are missing. The
   * seed lives only in the debug source set and is reached by name, so a
   * release build has neither it nor any permission to write; there this
   * answers `unsupported`.
   */
  @Command
  fun healthSeed(invoke: Invoke) {
    val seedClass = debugSeed()
    if (seedClass == null) {
      invoke.reject("Only a debug build can seed health data", UNSUPPORTED)
      return
    }
    val sdk = health.sdkStatus()
    if (sdk != HealthConnectClient.SDK_AVAILABLE) {
      invoke.reject(health.note(sdk) ?: "Health Connect is not available", UNSUPPORTED)
      return
    }
    scope.launch {
      try {
        val write = seedPermissions(seedClass)
        if (health.granted().containsAll(write)) {
          plant(invoke, seedClass)
        } else {
          activity.runOnUiThread {
            try {
              startActivityForResult(invoke, health.requestIntent(write), "seedPermitted")
            } catch (e: RuntimeException) {
              invoke.reject("Health Connect would not ask: ${describe(e)}")
            }
          }
        }
      } catch (e: Exception) {
        invoke.reject("Seeding Health Connect failed: ${describe(e)}")
      }
    }
  }

  @ActivityCallback
  fun seedPermitted(invoke: Invoke, result: ActivityResult) {
    val seedClass = debugSeed()
    if (seedClass == null) {
      invoke.reject("Only a debug build can seed health data", UNSUPPORTED)
      return
    }
    scope.launch {
      try {
        if (health.granted().containsAll(seedPermissions(seedClass))) {
          plant(invoke, seedClass)
        } else {
          invoke.reject("Health Connect did not allow writing the sample records")
        }
      } catch (e: Exception) {
        invoke.reject("Seeding Health Connect failed: ${describe(e)}")
      }
    }
  }

  private fun debugSeed(): Class<*>? = try {
    Class.forName(SEED_CLASS)
  } catch (e: ClassNotFoundException) {
    null
  }

  /** The permissions the seed writes with: `DebugSeed.permissions()`. */
  private fun seedPermissions(seedClass: Class<*>): Set<String> =
    (seedClass.getMethod("permissions").invoke(null) as? Set<*>)?.filterIsInstance<String>()?.toSet()
      ?: emptySet()

  /** Run `DebugSeed.seed(context)` and answer how many records it wrote. Blocks: call it off the main thread. */
  private fun plant(invoke: Invoke, seedClass: Class<*>) {
    val inserted = try {
      seedClass.getMethod("seed", Context::class.java).invoke(null, context) as? Int ?: 0
    } catch (e: InvocationTargetException) {
      throw (e.targetException as? Exception) ?: e
    }
    invoke.resolve(JSObject().put("inserted", inserted))
  }

  // ----- Speech on the phone itself ------------------------------------------------

  @Command
  fun speechStatus(invoke: Invoke) {
    scope.launch {
      try {
        invoke.resolve(
          JSObject()
            .put("hearing", availability(speech.hearingReason()))
            .put("speaking", availability(speech.speakingReason())),
        )
      } catch (e: Exception) {
        invoke.reject("Could not tell what speech this phone has: ${describe(e)}")
      }
    }
  }

  private fun availability(reason: String?): JSObject =
    JSObject().put("available", reason == null).put("reason", reason ?: JSONObject.NULL)

  @Command
  fun speechVoices(invoke: Invoke) {
    scope.launch {
      try {
        val voices = JSONArray()
        for (v in speech.voices()) {
          voices.put(
            JSONObject()
              .put("id", v.id)
              .put("name", v.name)
              .put("language", v.language)
              .put("natural", v.natural),
          )
        }
        invoke.resolve(JSObject().put("voices", voices))
      } catch (e: SpeechException) {
        invoke.reject(e.message, if (e.unsupported) UNSUPPORTED else null)
      } catch (e: Exception) {
        invoke.reject("Listing the phone's voices failed: ${describe(e)}")
      }
    }
  }

  @Command
  fun speechPrepare(invoke: Invoke) {
    val language = text(args(invoke), "language")
    scope.launch {
      try {
        if (Build.VERSION.SDK_INT < 33) throw SpeechException("Speech recognition on the phone itself needs Android 13", unsupported = true)
        speech.prepare(language)
        invoke.resolve(JSObject())
      } catch (e: SpeechException) {
        invoke.reject(e.message, if (e.unsupported) UNSUPPORTED else null)
      } catch (e: Exception) {
        invoke.reject("Getting the phone's recogniser ready failed: ${describe(e)}")
      }
    }
  }

  /** `pcm` is base64 of 16 kHz mono 16-bit little-endian samples. */
  @Command
  fun speechHear(invoke: Invoke) {
    val args = args(invoke)
    val pcm = text(args, "pcm")
    val language = text(args, "language")
    val expect = args.optJSONArray("expect")?.let { list ->
      (0 until list.length()).mapNotNull { list.optString(it, "").takeIf { w -> w.isNotBlank() } }
    } ?: emptyList()
    scope.launch {
      try {
        if (Build.VERSION.SDK_INT < 33) throw SpeechException("Speech recognition on the phone itself needs Android 13", unsupported = true)
        val samples = try {
          SpeechCodec.samplesOf(java.util.Base64.getDecoder().decode(pcm ?: ""))
        } catch (e: IllegalArgumentException) {
          throw SpeechException("The audio to hear was not 16-bit samples in base64")
        }
        val segments = JSONArray()
        for (seg in speech.hear(samples, language, expect)) {
          segments.put(JSONObject().put("startMs", seg.startMs).put("endMs", seg.endMs).put("text", seg.text))
        }
        invoke.resolve(JSObject().put("segments", segments))
      } catch (e: SpeechException) {
        invoke.reject(e.message, if (e.unsupported) UNSUPPORTED else null)
      } catch (e: Exception) {
        invoke.reject("Hearing on the phone failed: ${describe(e)}")
      }
    }
  }

  @Command
  fun speechSay(invoke: Invoke) {
    val args = args(invoke)
    val words = text(args, "text") ?: ""
    val voice = text(args, "voice")
    val speed = args.optDouble("speed", 1.0).toFloat()
    scope.launch {
      try {
        val (samples, rate) = speech.say(words, voice, speed)
        invoke.resolve(
          JSObject()
            .put("pcm", java.util.Base64.getEncoder().encodeToString(SpeechCodec.bytesOf(samples)))
            .put("sampleRate", rate),
        )
      } catch (e: SpeechException) {
        invoke.reject(e.message, if (e.unsupported) UNSUPPORTED else null)
      } catch (e: Exception) {
        invoke.reject("Speaking on the phone failed: ${describe(e)}")
      }
    }
  }

  // ----- App lock ----------------------------------------------------------------

  @Command
  fun lockStatus(invoke: Invoke) {
    invoke.resolve(appLock.status())
  }

  /** Answers when the person has, from the prompt's callback; this returns at once. */
  @Command
  fun lockAsk(invoke: Invoke) {
    appLock.ask(text(args(invoke), "reason"), invoke)
  }

  @Command
  fun lockWatch(invoke: Invoke) {
    appLock.watch(args(invoke).optBoolean("on", false))
    invoke.resolve(JSObject())
  }

  @Command
  fun lockAway(invoke: Invoke) {
    invoke.resolve(JSObject().put("ms", appLock.takeAway()))
  }

  /** A text argument; none when absent, `null` or blank. */
  private fun text(args: JSObject, name: String): String? =
    if (args.isNull(name)) null else args.optString(name, "").takeIf { it.isNotBlank() }

  // ----- Helpers -------------------------------------------------------------------

  /**
   * The command's arguments. A command called with no payload gets the JSON
   * `null`, which is not an object; that reads as no arguments.
   */
  private fun args(invoke: Invoke): JSObject = try {
    invoke.getArgs()
  } catch (e: Exception) {
    JSObject()
  }

  private fun describe(e: Throwable): String = e.message?.ifBlank { null } ?: e.javaClass.simpleName

  companion object {
    /** The rejection code the shell turns into `Error::Unsupported`. */
    private const val UNSUPPORTED = "unsupported"

    // `Permission` names, as the shell sends and reads them. Notifications
    // is also the alias of the one Android permission the plugin asks for
    // through Tauri (the class's annotation).
    private const val NOTIFICATIONS = "notifications"
    private const val USAGE_ACCESS = "usageAccess"
    private const val OVERLAY = "overlay"
    private const val BATTERY = "battery"
    private const val HEALTH = "health"
    private const val FAMILY_CONTROLS = "familyControls"

    private const val SEED_CLASS = "app.jatayu.phone.DebugSeed"
    private const val HOUR_MS = 60 * 60 * 1000L
    private const val GUARD_WAIT_MS = 1_500L
  }
}
