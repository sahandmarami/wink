package app.wink.phone

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** After a reboot or an update, bring instant delivery back (both broadcasts may start a foreground service). */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        when (intent.action) {
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED, "android.intent.action.QUICKBOOT_POWERON" -> {
                CheckWorker.schedule(ctx)
                if (Engine.prefs.pairing != null && Engine.prefs.keepAlive) Engine.startService()
            }
        }
    }
}
