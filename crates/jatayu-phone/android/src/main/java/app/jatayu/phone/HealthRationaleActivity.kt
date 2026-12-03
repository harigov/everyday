package app.jatayu.phone

import android.os.Bundle
import android.util.TypedValue
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import kotlin.math.roundToInt

/**
 * Why Jatayu asks Health Connect for data, and where it goes: what Health
 * Connect shows when the person taps the privacy link on its permission
 * sheet (`androidx.health.ACTION_SHOW_PERMISSIONS_RATIONALE`), and, on
 * Android 14 and later, from its settings (the manifest's
 * `ViewPermissionUsageActivity` alias). Health Connect will not show its
 * permission sheet to an app without one.
 *
 * What it reads, that it reads only what was allowed and writes nothing,
 * and that it all goes to one place: the owner's own computer, the one this
 * phone is paired with, into the vault's Health app.
 */
class HealthRationaleActivity : ComponentActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    setContentView(layout())
  }

  private fun dp(value: Int): Int = (value * resources.displayMetrics.density).roundToInt()

  private fun paragraph(text: String, sizeSp: Float): TextView = TextView(this).apply {
    this.text = text
    setTextSize(TypedValue.COMPLEX_UNIT_SP, sizeSp)
    layoutParams = LinearLayout.LayoutParams(
      LinearLayout.LayoutParams.MATCH_PARENT,
      LinearLayout.LayoutParams.WRAP_CONTENT,
    ).apply { topMargin = dp(16) }
  }

  private fun layout(): View {
    val column = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      addView(paragraph(getString(R.string.jatayu_phone_health_title), 24f))
      addView(paragraph(getString(R.string.jatayu_phone_health_reads), 16f))
      addView(paragraph(getString(R.string.jatayu_phone_health_where), 16f))
      addView(paragraph(getString(R.string.jatayu_phone_health_stop), 16f))
      addView(
        Button(this@HealthRationaleActivity).apply {
          text = getString(R.string.jatayu_phone_close)
          layoutParams = LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            LinearLayout.LayoutParams.WRAP_CONTENT,
          ).apply { topMargin = dp(32) }
          setOnClickListener { finish() }
        },
      )
    }
    val scroll = ScrollView(this).apply {
      addView(
        column,
        FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT),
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
}
