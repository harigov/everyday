package app.jatayu.phone

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * Brings the focus guard back after the phone restarts or the app is
 * updated, when it was on: nothing else would, since the app itself may not
 * be opened for days. Both broadcasts are among the few moments Android
 * lets an app in the background start a foreground service, and `specialUse`
 * is a type it allows from boot.
 */
class BootReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    when (intent.action) {
      Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED ->
        if (GuardService.shouldRun(context)) GuardService.start(context)
    }
  }
}
