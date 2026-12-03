package app.jatayu.phone

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log

/**
 * Debug builds only: [DebugSeed] from the command line, so an emulator's
 * empty Health Connect can be given a day of records without the app's
 * interface -- which has no reason to offer such a thing:
 *
 * ```sh
 * adb shell pm grant app.jatayu.Jatayu android.permission.health.WRITE_STEPS   # and the rest
 * adb shell am broadcast -n app.jatayu.Jatayu/app.jatayu.phone.DebugSeedReceiver
 * ```
 *
 * Exported only to a sender holding `DUMP` (see the debug manifest): the
 * shell user that `adb` runs as has it, and no ordinary app can.
 */
class DebugSeedReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val pending = goAsync()
    Thread {
      try {
        val inserted = DebugSeed.seed(context)
        Log.i("Jatayu", "health seed: $inserted records written")
        pending.resultData = "inserted=$inserted"
      } catch (e: Exception) {
        Log.w("Jatayu", "health seed failed: $e")
        pending.resultData = "failed: ${e.message}"
      } finally {
        pending.finish()
      }
    }.start()
  }
}
