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

/** Keeps transfers (and, with "always connected", the chat) alive while the app is in the background. */
class TransferService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    override fun onBind(intent: Intent?): IBinder? = null

    private fun note(): android.app.Notification {
        val road = when (Engine.road.value) { "lan" -> "وای‌فای (مستقیم)"; "bale" -> "از راه بله"; "offline" -> "بدون اینترنت"; else -> "در حال اتصال…" }
        val busy = Engine.busy.value
        val text = if (busy > 0) "در حال انتقال $busy مورد · $road" else "متصل به ${Engine.pcName.value.ifEmpty { "کامپیوتر" }} · $road"
        return NotificationCompat.Builder(this, Notifier.CH_SERVICE)
            .setSmallIcon(R.drawable.ic_stat)
            .setContentTitle("Wink")
            .setContentText(text)
            .setOngoing(true)
            .setSilent(true)
            .setContentIntent(Notifier.openApp(this))
            .build()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (Build.VERSION.SDK_INT >= 34) startForeground(1, note(), ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        else startForeground(1, note())
        if (!Engine.serviceOn) {
            Engine.serviceOn = true
            scope.launch {
                var idle = 0
                while (true) {
                    delay(3000)
                    try { NotificationManagerCompat.from(this@TransferService).notify(1, note()) } catch (_: SecurityException) {}
                    idle = if (Engine.busy.value == 0) idle + 1 else 0
                    if (Engine.prefs.pairing == null || (!Engine.prefs.keepAlive && idle >= 3)) { stopSelf(); break }
                }
            }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        Engine.serviceOn = false
        scope.cancel()
        super.onDestroy()
    }
}
