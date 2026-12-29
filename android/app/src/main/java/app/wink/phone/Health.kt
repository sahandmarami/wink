package app.wink.phone

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import kotlinx.coroutines.flow.MutableStateFlow

/**
 * What stands between a PC message and a notification on the phone, read again every time Wink comes
 * to the front: notifications allowed at all, and whether Android (Samsung especially) may put Wink to
 * sleep in the background. The chat shows a banner and Settings a row for each one that is off.
 */
object Health {
    val notifOk = MutableStateFlow(true)
    val batteryOk = MutableStateFlow(true)
    /** Bumped when a notification was tapped: the UI jumps to the chat tab. */
    val openChat = MutableStateFlow(0)

    fun refresh(ctx: Context) {
        notifOk.value = Notifier.canShow(ctx)
        batteryOk.value = ignoringBattery(ctx)
    }

    fun ignoringBattery(ctx: Context): Boolean {
        val pm = ctx.getSystemService(Context.POWER_SERVICE) as PowerManager
        return pm.isIgnoringBatteryOptimizations(ctx.packageName)
    }

    /** Android's own "allow Wink to run in the background?" dialog; the settings list if a phone hides it. */
    @SuppressLint("BatteryLife")
    fun askBattery(ctx: Context) {
        val tries = listOf(
            Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:" + ctx.packageName)),
            Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
            appDetails(ctx),
        )
        for (i in tries) {
            try { ctx.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); return } catch (_: Exception) {}
        }
    }

    fun notifSettings(ctx: Context) {
        val i = if (Build.VERSION.SDK_INT >= 26) Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, ctx.packageName)
        else appDetails(ctx)
        try { ctx.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: Exception) {
            try { ctx.startActivity(appDetails(ctx).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: Exception) {}
        }
    }

    /** App info (on Samsung: Battery → Unrestricted lives here). */
    fun appDetails(ctx: Context) = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + ctx.packageName))
}
