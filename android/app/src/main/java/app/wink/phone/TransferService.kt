package app.wink.phone

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Runs only while something is moving (a chat transfer to/from the PC, or a phone-to-phone share), so
 * Android does not kill a big upload halfway. It stops by itself a few seconds after the last transfer.
 * With "instant delivery" on it stays, on a silent channel the user can hide.
 */
class TransferService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    override fun onBind(intent: Intent?): IBinder? = null

    private fun note(): android.app.Notification {
        val busy = Engine.busy.value + Share.busy.value
        val keep = Engine.prefs.keepAlive && busy == 0
        val road = when (Engine.road.value) { "lan" -> "وای‌فای (مستقیم)"; "bale" -> "از راه بله"; "offline" -> "بدون اینترنت"; else -> "در حال اتصال…" }
        val text = when {
            Share.busy.value > 0 -> "اشتراک با گوشی دیگر در جریان است"
            busy > 0 -> "در حال انتقال $busy مورد · $road"
            else -> "آماده‌ی دریافت فوری از ${Engine.pcName.value.ifEmpty { "کامپیوتر" }} · برای مخفی‌کردن این اعلان، نگهش دار"
        }
        return NotificationCompat.Builder(this, if (keep) Notifier.CH_SERVICE else Notifier.CH_XFER)
            .setSmallIcon(R.drawable.ic_stat)
            .setContentTitle("Wink")
            .setContentText(text)
            .setOngoing(true)
            .setSilent(true)
            .setPriority(if (keep) NotificationCompat.PRIORITY_MIN else NotificationCompat.PRIORITY_LOW)
            .setContentIntent(Notifier.openApp(this, 1))
            .build()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        try {
            if (Build.VERSION.SDK_INT >= 34) startForeground(1, note(), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
            else startForeground(1, note())
        } catch (_: Exception) {
            stopSelf(); return START_NOT_STICKY
        }
        if (!Engine.serviceOn) {
            Engine.serviceOn = true
            scope.launch {
                var idle = 0
                while (true) {
                    delay(2500)
                    try { NotificationManagerCompat.from(this@TransferService).notify(1, note()) } catch (_: SecurityException) {}
                    idle = if (Engine.busy.value + Share.busy.value == 0) idle + 1 else 0
                    val keep = Engine.prefs.keepAlive && Engine.prefs.pairing != null
                    if (!keep && idle >= 3) { stopSelf(); break }
                }
            }
        }
        return if (Engine.prefs.keepAlive) START_STICKY else START_NOT_STICKY
    }

    override fun onDestroy() {
        Engine.serviceOn = false
        scope.cancel()
        super.onDestroy()
    }
}
