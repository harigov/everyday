package app.jatayu.phone

import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.drawable.Drawable
import android.os.Build

/**
 * The names (and icons) the launcher shows for apps, by package, remembered
 * for as long as this lives.
 *
 * An app this one cannot see -- package visibility lets it see apps with a
 * launcher icon, launchers and Health Connect, through the manifest's
 * `<queries>` -- or one that has gone answers its package name, which is at
 * least something a person can look up.
 */
class AppLabels(context: Context) {
  private val pm: PackageManager = context.applicationContext.packageManager
  private val names = HashMap<String, String>()

  fun label(app: String): String = synchronized(names) {
    names.getOrPut(app) {
      info(app)?.let { pm.getApplicationLabel(it).toString().trim() }?.ifEmpty { null } ?: app
    }
  }

  fun icon(app: String): Drawable? = info(app)?.let {
    try {
      pm.getApplicationIcon(it)
    } catch (e: RuntimeException) {
      null
    }
  }

  private fun info(app: String): ApplicationInfo? = try {
    if (Build.VERSION.SDK_INT >= 33) {
      pm.getApplicationInfo(app, PackageManager.ApplicationInfoFlags.of(0))
    } else {
      @Suppress("DEPRECATION")
      pm.getApplicationInfo(app, 0)
    }
  } catch (e: PackageManager.NameNotFoundException) {
    null
  }
}
