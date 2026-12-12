package app.jatayu.Jatayu

import android.Manifest
import android.content.pm.PackageManager
import android.os.Bundle
import android.view.View
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

/**
 * The phone shell's one window: Tauri's activity, drawn edge to edge, with the
 * screen's edges told to the page.
 *
 * Edge to edge, the page runs under the status bar and the gesture bar, and
 * has to keep its own controls clear of them. CSS's `env(safe-area-inset-*)`
 * is meant to say how far, but Android's webview says it for some edges and
 * versions and not others (133 gives the status bar and not the gesture
 * bar). So this measures them itself and hands them over, in CSS pixels:
 * `window.JatayuInsets.get()` when the page starts, and a
 * `jatayu:insets` event whenever they change -- the phone turned, the
 * keyboard up. `ui/src/lib/phone.svelte.ts` turns them into `--safe-*`.
 *
 * The keyboard pushes the page up rather than covering it: the window's
 * content is padded by the keyboard's height, so the webview is that much
 * shorter and the field being typed in stays on screen.
 *
 * And the microphone, which Android lets the app use only once the person
 * has allowed it: `window.JatayuMic.granted()` says whether they have,
 * `request()` asks, and the answer comes back as a `jatayu:mic` event.
 * Talking to the assistant asks the first time (`ui/src/lib/voice.svelte.ts`);
 * the audio itself is the Rust side's, through AAudio.
 *
 * And the status bar's clock and icons, drawn over the page: dark over a
 * light theme and light over a dark one, which only the page knows --
 * `window.JatayuWindow.setDark()`, from `ui/src/lib/phone.svelte.ts`.
 *
 * And the back button, which while the app lock's cover is up must not close
 * anything under it: `window.JatayuWindow.holdBack()`, from the same file.
 */
class MainActivity : TauriActivity() {
  @Volatile private var edges = """{"top":0,"right":0,"bottom":0,"left":0,"keyboard":0}"""
  private var webView: WebView? = null

  /** Back while the app is locked: out of it, and nothing in it closed. */
  private val leave = object : OnBackPressedCallback(true) {
    override fun handleOnBackPressed() {
      moveTaskToBack(true)
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    webView.addJavascriptInterface(Edges(), "JatayuInsets")
    webView.addJavascriptInterface(Microphone(), "JatayuMic")
    webView.addJavascriptInterface(Appearance(), "JatayuWindow")
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
      view.setPadding(0, 0, 0, keyboard)
      val d = resources.displayMetrics.density
      // Over the keyboard the gesture bar is the keyboard's business: the
      // page ends at its top edge.
      val bottom = if (keyboard > 0) 0 else bars.bottom
      edges = """{"top":${bars.top / d},"right":${bars.right / d},"bottom":${bottom / d},""" +
        """"left":${bars.left / d},"keyboard":${keyboard / d}}"""
      val event = "window.dispatchEvent(new CustomEvent('jatayu:insets', { detail: $edges }))"
      webView.post { webView.evaluateJavascript(event, null) }
      // The keyboard is handled here, so the webview is not told of it as
      // well and does not make room for it a second time.
      WindowInsetsCompat.Builder(insets)
        .setInsets(WindowInsetsCompat.Type.ime(), Insets.NONE)
        .build()
    }
  }

  /** What the page reads at startup, before any change has been sent. */
  inner class Edges {
    @JavascriptInterface
    fun get(): String = edges
  }

  /** `window.JatayuWindow`: what the page says of the window around it. */
  inner class Appearance {
    /**
     * Added each time, with the activity's own lifecycle, so that it is asked
     * ahead of Tauri's callback, which goes back in the page -- and still is
     * after the activity has been away, when both are added again in the
     * order they were.
     */
    @JavascriptInterface
    fun holdBack(on: Boolean) {
      runOnUiThread {
        leave.remove()
        if (on) onBackPressedDispatcher.addCallback(this@MainActivity, leave)
      }
    }

    @JavascriptInterface
    fun setDark(dark: Boolean) {
      runOnUiThread {
        WindowCompat.getInsetsController(window, window.decorView).apply {
          isAppearanceLightStatusBars = !dark
          isAppearanceLightNavigationBars = !dark
        }
      }
    }
  }

  inner class Microphone {
    @JavascriptInterface
    fun granted(): Boolean =
      checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    @JavascriptInterface
    fun request() {
      runOnUiThread { requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), MICROPHONE) }
    }
  }

  @Deprecated("The activity-result API is the newer way; this is the one Tauri's activity takes.")
  override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<out String>,
    grantResults: IntArray,
  ) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    if (requestCode != MICROPHONE) return
    val granted = grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED
    val event = "window.dispatchEvent(new CustomEvent('jatayu:mic', { detail: $granted }))"
    webView?.let { view -> view.post { view.evaluateJavascript(event, null) } }
  }

  /**
   * Back with nothing left to go back to in the page -- every layer closed
   * (`ui/src/lib/phone.svelte.ts`) -- leaves the app the way Android's own
   * apps leave: to the background, with the process and its connection to
   * the computer kept. Finishing the activity instead tore the process down
   * under the threads still using it (a FORTIFY abort on a destroyed mutex),
   * and coming back meant starting and reconnecting from nothing.
   */
  @Deprecated("Tauri's activity routes back through this when the page has no history left.")
  override fun onBackPressed() {
    moveTaskToBack(true)
  }

  private companion object {
    const val MICROPHONE = 4710
  }
}
