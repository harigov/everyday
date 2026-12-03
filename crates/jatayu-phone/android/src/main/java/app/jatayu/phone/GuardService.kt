package app.jatayu.phone

import android.app.AppOpsManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.SharedPreferences
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import java.time.ZoneId

/**
 * The focus guard on Android: a foreground service that keeps Screen time's
 * limits on this phone.
 *
 * Android has no public way to put a time limit on another app (Digital
 * Wellbeing's timers sit on system-only APIs), so the guard watches: while
 * the screen is on and unlocked it looks once a second at which app is in
 * front (from `UsageStatsManager`'s events, [GuardEngine.frontApp]), and if
 * an enforced limit covering that app says it may not be used now -- out of
 * minutes, outside its hours, between sessions -- it brings [BlockActivity]
 * up over it. A foreground service alone may not start an activity from the
 * background; "Display over other apps" is what allows it. Without that
 * permission the guard posts a heads-up notification instead, at most once
 * every five minutes per app.
 *
 * It runs with no Rust and no webview: it reads its orders from
 * [GuardStore], which `setGuard` writes and [BootReceiver] reads after a
 * restart, and is told of new ones through SharedPreferences' change
 * listener. It stops itself when the guard is turned off, when no enabled
 * limit names an app, or when usage access is gone -- it watches that
 * app-op, and checks it at every look, so that it never sits blind behind
 * its notice. With the screen off it does nothing at all: it waits for the
 * screen to come back on.
 *
 * Android may refuse to let it into the foreground: from Android 12 a
 * service started while the app is in the background -- the sticky service
 * Android brings back after killing the process, say -- may go there only
 * with an exemption, such as battery optimisation off. Then it stops at
 * once, and is not brought back until the app is opened or the phone
 * restarts ([PhonePlugin.onResume], [BootReceiver]), rather than crash the
 * process, and crash it again at every retry.
 *
 * Its notification is the low-importance "Focus guard is on", which a
 * foreground service must show; tapping it opens the app. While the service
 * runs it also keeps the app's process alive, so the shell's sync goes on in
 * the background (docs/plans/phone.md, "Shape").
 */
class GuardService : Service() {
  private lateinit var store: GuardStore
  private lateinit var engine: GuardEngine
  private lateinit var reader: UsageReader
  private lateinit var thread: HandlerThread
  private lateinit var worker: Handler

  @Volatile private var polling = false
  /** It went into the foreground: everything below [channels] in [onCreate] was set up. */
  private var foreground = false
  private var lastCoverApp: String? = null
  private var lastCoverAt = 0L
  /** The block screen has been seen in front since the guard last brought it up. */
  private var coverSeen = true

  private val tick = object : Runnable {
    override fun run() {
      look()
      if (polling) worker.postDelayed(this, POLL_MS)
    }
  }

  private val screen = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
      when (intent.action) {
        Intent.ACTION_SCREEN_OFF -> worker.post { stopPolling() }
        Intent.ACTION_SCREEN_ON, Intent.ACTION_USER_PRESENT -> worker.post { startPolling() }
      }
    }
  }

  // Held in a field: SharedPreferences keeps only a weak reference to it.
  private val orders = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
    if (key == null || key in GuardStore.ORDERS) worker.post { reload() }
  }

  /** Usage access was turned on or off in Settings: carry on, or stop. */
  private val access = AppOpsManager.OnOpChangedListener { _, _ -> worker.post { reload() } }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    running = true
    store = GuardStore(this)
    thread = HandlerThread("jatayu-guard").also { it.start() }
    worker = Handler(thread.looper)
    channels()
    foreground = goForeground()
    if (!foreground) {
      running = false
      stopSelf()
      return
    }
    engine = GuardEngine(this)
    reader = UsageReader(this)
    store.listen(orders)
    val filter = IntentFilter().apply {
      addAction(Intent.ACTION_SCREEN_ON)
      addAction(Intent.ACTION_SCREEN_OFF)
      addAction(Intent.ACTION_USER_PRESENT)
    }
    ContextCompat.registerReceiver(this, screen, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    appOps().startWatchingMode(AppOpsManager.OPSTR_GET_USAGE_STATS, packageName, access)
    worker.post { startPolling() }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    // Every startForegroundService wants startForeground again, even for a
    // service already running; the notification is the same one. Refused,
    // here or in onCreate: stop, and do not ask Android to bring it back.
    if (!foreground || !goForeground()) {
      running = false
      stopSelf()
      return START_NOT_STICKY
    }
    // Started again (by setGuard, at boot, or by the system bringing a
    // sticky service back): orders may have changed.
    worker.post { reload() }
    return START_STICKY
  }

  override fun onDestroy() {
    running = false
    polling = false
    store.unlisten(orders)
    // Harmless for a listener that was never registered.
    appOps().stopWatchingMode(access)
    try {
      unregisterReceiver(screen)
    } catch (e: IllegalArgumentException) {
      // Never registered: onCreate did not get that far.
    }
    worker.removeCallbacksAndMessages(null)
    thread.quitSafely()
    super.onDestroy()
  }

  // ----- Orders --------------------------------------------------------------

  private fun reload() {
    if (!shouldRun(this)) {
      Log.i(TAG, "focus guard: nothing to keep, stopping")
      polling = false
      ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
      stopSelf()
      return
    }
    engine.reload()
    // The count of limits in the notification may have changed.
    val manager = NotificationManagerCompat.from(this)
    if (manager.areNotificationsEnabled()) {
      try {
        manager.notify(ONGOING_ID, ongoing())
      } catch (e: SecurityException) {
        // Notifications were turned off between the check and now.
      }
    }
    startPolling()
  }

  // ----- Looking -------------------------------------------------------------

  private fun startPolling() {
    if (polling) return
    if (!engine.canSee()) {
      // Usage access went while nobody was looking (the screen was off):
      // stop rather than keep a notice up over a guard that cannot see.
      // reload() cannot come back here, since it stops first.
      worker.post { reload() }
      return
    }
    polling = true
    worker.removeCallbacks(tick)
    worker.post(tick)
  }

  private fun stopPolling() {
    polling = false
    worker.removeCallbacks(tick)
    engine.screenOff()
  }

  /** One look: the app in front, and whether a limit says it must be covered. */
  private fun look() {
    try {
      if (!reader.screenOn()) {
        // Locked, or the screen went off before its broadcast arrived; the
        // lock screen is not an app, and the unlock starts looking again.
        stopPolling()
        return
      }
      if (!engine.canSee()) {
        // Usage access was taken away: stop for good (reload() finds there
        // is nothing to do), until it is given back and the app opened.
        // Posted, not called, so that this tick ends before reload() could
        // start another.
        stopPolling()
        worker.post { reload() }
        return
      }
      val now = System.currentTimeMillis()
      val zone = ZoneId.systemDefault()
      val app = engine.frontApp(now) ?: return
      if (app == packageName) coverSeen = true
      val verdict = engine.verdict(app, now, zone) ?: return
      cover(verdict, now, zone)
    } catch (e: RuntimeException) {
      // Never let one bad look stop the guard: the next one is a second away.
      Log.w(TAG, "focus guard: a look failed", e)
    }
  }

  private fun cover(verdict: Verdict, now: Long, zone: ZoneId) {
    if (Settings.canDrawOverlays(this)) {
      // The block screen takes a moment to come up and be seen in front;
      // the looks in between still see the app, and must not start it again.
      val again = verdict.app == lastCoverApp
      if (again && now - lastCoverAt in 0 until COVER_AGAIN_MS) return
      // Brought up for this app before and never seen in front since: Android
      // refused the start without saying so (it does, for a background start
      // it does not allow). Say it in a notification as well, so that the
      // person hears of it some way.
      if (again && !coverSeen) notifyOutOfTime(verdict, now, zone)
      lastCoverApp = verdict.app
      lastCoverAt = now
      coverSeen = false
      try {
        startActivity(BlockActivity.intent(this, verdict.app, verdict.limit.id))
      } catch (e: RuntimeException) {
        Log.w(TAG, "focus guard: could not bring the block screen up", e)
        notifyOutOfTime(verdict, now, zone)
      }
    } else {
      notifyOutOfTime(verdict, now, zone)
    }
  }

  /** Without display-over-apps: say so in a notification, at most every few minutes per app. */
  private fun notifyOutOfTime(verdict: Verdict, now: Long, zone: ZoneId) {
    val last = store.lastCovered(verdict.app)
    if (now - last in 0 until NOTIFY_AGAIN_MS) return
    val manager = NotificationManagerCompat.from(this)
    if (!manager.areNotificationsEnabled()) return
    val name = engine.label(verdict.app)
    val words = Limits.words(verdict.limit, verdict.status, now, zone, name)
    val text = listOf(words.opens, getString(R.string.jatayu_phone_blocked_tap)).filter { it.isNotEmpty() }
      .joinToString(" ")
    val open = PendingIntent.getActivity(
      this,
      verdict.app.hashCode(),
      BlockActivity.intent(this, verdict.app, verdict.limit.id),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
    val note = NotificationCompat.Builder(this, BLOCKED_CHANNEL)
      .setSmallIcon(R.drawable.jatayu_phone_hourglass)
      .setContentTitle(words.title)
      .setContentText(text)
      .setStyle(NotificationCompat.BigTextStyle().bigText(text))
      .setCategory(NotificationCompat.CATEGORY_REMINDER)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setContentIntent(open)
      .setAutoCancel(true)
      .build()
    try {
      manager.notify(verdict.app, BLOCKED_ID, note)
      store.markCovered(verdict.app, now)
    } catch (e: SecurityException) {
      // Notifications were turned off between the check and now.
    }
  }

  // ----- Notifications -------------------------------------------------------

  private fun channels() {
    val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    val on = NotificationChannel(
      ONGOING_CHANNEL,
      getString(R.string.jatayu_phone_guard_channel),
      NotificationManager.IMPORTANCE_LOW,
    ).apply {
      description = getString(R.string.jatayu_phone_guard_channel_about)
      setShowBadge(false)
    }
    val blocked = NotificationChannel(
      BLOCKED_CHANNEL,
      getString(R.string.jatayu_phone_blocked_channel),
      NotificationManager.IMPORTANCE_HIGH,
    ).apply {
      description = getString(R.string.jatayu_phone_blocked_channel_about)
    }
    manager.createNotificationChannel(on)
    manager.createNotificationChannel(blocked)
  }

  private fun ongoing(): Notification {
    val limits = store.enforced().size
    val launch = packageManager.getLaunchIntentForPackage(packageName)?.let {
      PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }
    return NotificationCompat.Builder(this, ONGOING_CHANNEL)
      .setSmallIcon(R.drawable.jatayu_phone_hourglass)
      .setContentTitle(getString(R.string.jatayu_phone_guard_on))
      .setContentText(resources.getQuantityString(R.plurals.jatayu_phone_guard_limits, limits, limits))
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setShowWhen(false)
      .setCategory(NotificationCompat.CATEGORY_SERVICE)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
      .apply { if (launch != null) setContentIntent(launch) }
      .build()
  }

  /**
   * Into the foreground with the ongoing notice. False when Android would
   * not have it: `ForegroundServiceStartNotAllowedException` from Android
   * 12, for a start from the background without an exemption, which is an
   * `IllegalStateException` like the refusals of older versions; or a
   * `SecurityException`, should the special-use permission be missing.
   */
  private fun goForeground(): Boolean {
    val note = ongoing()
    return try {
      if (Build.VERSION.SDK_INT >= 34) {
        ServiceCompat.startForeground(this, ONGOING_ID, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
      } else {
        startForeground(ONGOING_ID, note)
      }
      true
    } catch (e: IllegalStateException) {
      Log.w(TAG, "focus guard: Android would not let it run in the foreground now", e)
      false
    } catch (e: SecurityException) {
      Log.w(TAG, "focus guard: Android would not let it run in the foreground", e)
      false
    }
  }

  private fun appOps(): AppOpsManager = getSystemService(Context.APP_OPS_SERVICE) as AppOpsManager

  companion object {
    private const val TAG = "Jatayu"
    private const val ONGOING_CHANNEL = "jatayu.phone.guard"
    private const val BLOCKED_CHANNEL = "jatayu.phone.guard.out-of-time"
    private const val ONGOING_ID = 7401
    private const val BLOCKED_ID = 7402
    private const val POLL_MS = 1_000L
    private const val COVER_AGAIN_MS = 1_500L
    private const val NOTIFY_AGAIN_MS = 5 * 60 * 1000L

    /** The service is running (in this process: the plugin asks for its status). */
    @Volatile
    var running = false
      private set

    /**
     * The guard has something to do: it is on, an enabled limit names an
     * app, and usage access lets it see which app is in front.
     */
    fun shouldRun(context: Context): Boolean {
      val store = GuardStore(context)
      return store.enabled && store.enforced().isNotEmpty() && UsageReader(context).hasAccess()
    }

    /**
     * Start the service. False when Android refused: an app in the
     * background may start a foreground service only in some cases (at
     * boot, from a notification, with battery optimisation off, ...).
     */
    fun start(context: Context): Boolean = try {
      ContextCompat.startForegroundService(context, Intent(context, GuardService::class.java))
      true
    } catch (e: RuntimeException) {
      Log.w(TAG, "focus guard: Android would not start it now", e)
      false
    }

    fun stop(context: Context) {
      context.stopService(Intent(context, GuardService::class.java))
    }
  }
}
