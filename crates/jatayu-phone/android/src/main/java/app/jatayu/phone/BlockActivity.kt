package app.jatayu.phone

import android.content.Context
import android.content.Intent
import android.graphics.drawable.Drawable
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.time.ZoneId
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import kotlin.math.roundToInt

/**
 * The screen the focus guard covers an app with when a limit says it may not
 * be used now -- the phone's counterpart of the browser extension's blocked
 * page, saying the same things in the same words ([Limits.words]): which
 * app, under which limit, why ("You’ve used your 30 minutes on Instagram
 * today", "Instagram is blocked on weekdays 9:00–17:00"), and when it opens
 * again.
 *
 * Two ways out, and no way past:
 *
 * - **Start a session**, when the limit opens in sessions and one may start
 *   now (not in a cooldown, sessions left today): it is kept in
 *   [GuardStore], and this screen closes so the app shows again.
 * - **Close**, or back, goes to the home screen.
 *
 * It runs in a task of its own (the manifest's `taskAffinity`), kept out of
 * Recents, so that the app it covers cannot be reached by going back. The
 * layout is built here rather than in XML: it is small, and it takes its
 * colours from the platform's light or dark theme ([R.style.Theme_JatayuPhone]).
 *
 * What it says is worked out afresh whenever it comes to the front, on a
 * thread of its own (reading today's usage takes a moment); if the limit
 * no longer stops the app -- a window ended, the limit was changed -- it
 * simply closes.
 */
class BlockActivity : ComponentActivity() {
  private val worker: ExecutorService = Executors.newSingleThreadExecutor()
  private lateinit var engine: GuardEngine

  private var app = ""
  private var limitId = ""

  private lateinit var icon: ImageView
  private lateinit var appName: TextView
  private lateinit var heading: TextView
  private lateinit var detail: TextView
  private lateinit var opens: TextView
  private lateinit var limitName: TextView
  private lateinit var start: Button

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    engine = GuardEngine(this)
    read(intent)
    setContentView(layout())
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() = goHome()
    })
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    read(intent)
  }

  override fun onResume() {
    super.onResume()
    refresh()
  }

  override fun onDestroy() {
    worker.shutdownNow()
    super.onDestroy()
  }

  private fun read(intent: Intent?) {
    app = intent?.getStringExtra(EXTRA_APP) ?: ""
    limitId = intent?.getStringExtra(EXTRA_LIMIT) ?: ""
  }

  // ----- What it says ----------------------------------------------------------

  /** Everything the screen shows, worked out off the main thread. */
  private class Shown(
    val icon: Drawable?,
    val appName: String,
    val limitName: String,
    val words: LimitWords,
  )

  private fun refresh() {
    val app = this.app
    val limitId = this.limitId
    if (app.isEmpty() || limitId.isEmpty()) {
      finish()
      return
    }
    worker.execute {
      val now = System.currentTimeMillis()
      val zone = ZoneId.systemDefault()
      val verdict = engine.look(app, limitId, now, zone)
      val shown = verdict?.takeIf { !it.status.open }?.let {
        val name = engine.label(app)
        Shown(
          icon = AppLabels(this).icon(app),
          appName = name,
          limitName = it.limit.name,
          words = Limits.words(it.limit, it.status, now, zone, name),
        )
      }
      runOnUiThread {
        if (isFinishing || isDestroyed) return@runOnUiThread
        if (shown == null) finish() else show(shown)
      }
    }
  }

  private fun show(shown: Shown) {
    icon.setImageDrawable(shown.icon)
    icon.visibility = if (shown.icon != null) View.VISIBLE else View.GONE
    appName.text = shown.appName
    heading.text = shown.words.title
    setText(detail, shown.words.detail)
    setText(opens, shown.words.opens)
    setText(
      limitName,
      if (shown.limitName.isNotEmpty()) getString(R.string.jatayu_phone_block_limit, shown.limitName) else "",
    )
    start.text = shown.words.startLabel
    start.visibility = if (shown.words.startLabel.isNotEmpty()) View.VISIBLE else View.GONE
    start.isEnabled = true
  }

  private fun setText(view: TextView, text: String) {
    view.text = text
    view.visibility = if (text.isNotEmpty()) View.VISIBLE else View.GONE
  }

  // ----- The two ways out ------------------------------------------------------

  private fun startSession() {
    start.isEnabled = false
    val limitId = this.limitId
    worker.execute {
      val result = engine.startSession(limitId, System.currentTimeMillis(), ZoneId.systemDefault())
      runOnUiThread {
        if (isFinishing || isDestroyed) return@runOnUiThread
        // Started: the app it covered shows again. Refused (the limit
        // changed under it): say what is true now.
        if (result?.ok == true) finish() else refresh()
      }
    }
  }

  private fun goHome() {
    val home = Intent(Intent.ACTION_MAIN)
      .addCategory(Intent.CATEGORY_HOME)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    try {
      startActivity(home)
    } catch (e: RuntimeException) {
      // No home screen to go to is not a reason to stay.
    }
    finish()
  }

  // ----- The layout ------------------------------------------------------------

  private fun dp(value: Int): Int = (value * resources.displayMetrics.density).roundToInt()

  private fun themeColor(attr: Int): Int {
    val value = TypedValue()
    theme.resolveAttribute(attr, value, true)
    return if (value.resourceId != 0) getColor(value.resourceId) else value.data
  }

  private fun text(sizeSp: Float, secondary: Boolean = false): TextView = TextView(this).apply {
    setTextSize(TypedValue.COMPLEX_UNIT_SP, sizeSp)
    gravity = Gravity.CENTER_HORIZONTAL
    if (secondary) setTextColor(themeColor(android.R.attr.textColorSecondary))
    layoutParams = LinearLayout.LayoutParams(
      LinearLayout.LayoutParams.MATCH_PARENT,
      LinearLayout.LayoutParams.WRAP_CONTENT,
    ).apply { topMargin = dp(12) }
  }

  private fun layout(): View {
    icon = ImageView(this).apply {
      layoutParams = LinearLayout.LayoutParams(dp(64), dp(64)).apply { gravity = Gravity.CENTER_HORIZONTAL }
      contentDescription = null
    }
    appName = text(16f, secondary = true)
    heading = text(24f).apply { setTextColor(themeColor(android.R.attr.textColorPrimary)) }
    detail = text(16f)
    opens = text(16f)
    limitName = text(14f, secondary = true)
    start = Button(this).apply {
      layoutParams = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT,
        LinearLayout.LayoutParams.WRAP_CONTENT,
      ).apply { topMargin = dp(32) }
      visibility = View.GONE
      setOnClickListener { startSession() }
    }
    val close = Button(this).apply {
      text = getString(R.string.jatayu_phone_close)
      layoutParams = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT,
        LinearLayout.LayoutParams.WRAP_CONTENT,
      ).apply { topMargin = dp(12) }
      setOnClickListener { goHome() }
    }
    val column = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      gravity = Gravity.CENTER_HORIZONTAL
      for (view in listOf(icon, appName, heading, detail, opens, limitName, start, close)) addView(view)
    }
    val scroll = ScrollView(this).apply {
      isFillViewport = true
      addView(
        LinearLayout(this@BlockActivity).apply {
          orientation = LinearLayout.VERTICAL
          gravity = Gravity.CENTER
          addView(
            column,
            LinearLayout.LayoutParams(
              minOf(dp(420), resources.displayMetrics.widthPixels),
              LinearLayout.LayoutParams.WRAP_CONTENT,
            ),
          )
        },
        FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT),
      )
    }
    // Drawn edge to edge (Android 15 and later insist): keep clear of the
    // status and navigation bars and any cut-out.
    val pad = dp(24)
    ViewCompat.setOnApplyWindowInsetsListener(scroll) { view, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
      view.setPadding(pad + bars.left, pad + bars.top, pad + bars.right, pad + bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
    scroll.setPadding(pad, pad, pad, pad)
    return scroll
  }

  companion object {
    private const val EXTRA_APP = "app.jatayu.phone.extra.APP"
    private const val EXTRA_LIMIT = "app.jatayu.phone.extra.LIMIT"

    /** The intent that covers `app` for limit `limitId`, from the guard's service. */
    fun intent(context: Context, app: String, limitId: String): Intent =
      Intent(context, BlockActivity::class.java)
        .putExtra(EXTRA_APP, app)
        .putExtra(EXTRA_LIMIT, limitId)
        .addFlags(
          Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION,
        )
  }
}
