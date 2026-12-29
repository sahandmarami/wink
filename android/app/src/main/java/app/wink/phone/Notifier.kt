package app.wink.phone

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person

/**
 * Notifications. Since 2.8.0 there is no permanent "connected" notification any more: the foreground
 * service only runs while something is being transferred (or when the user turns on instant delivery,
 * and then on a silent channel they can hide). Messages from the PC get a proper chat notification.
 */
object Notifier {
    const val CH_SERVICE = "link"        // the optional always-on service (silent, min importance)
    const val CH_XFER = "transfer"       // a transfer in progress (low importance, silent)
    const val CH_MSG = "messages2"       // messages from the PC (high importance: heads-up)
    private const val ID_MSG = 2
    private val unread = mutableListOf<String>()

    fun channels(ctx: Context) {
        if (Build.VERSION.SDK_INT < 26) return
        val nm = ctx.getSystemService(NotificationManager::class.java)
        try { nm.deleteNotificationChannel("messages") } catch (_: Exception) {}
        nm.createNotificationChannel(NotificationChannel(CH_SERVICE, "دریافت فوری در پس‌زمینه", NotificationManager.IMPORTANCE_MIN).apply {
            setShowBadge(false); description = "فقط وقتی «دریافت فوری» روشن است. می‌توانی این دسته را مخفی کنی."
        })
        nm.createNotificationChannel(NotificationChannel(CH_XFER, "انتقال فایل", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) })
        nm.createNotificationChannel(NotificationChannel(CH_MSG, "پیام‌های کامپیوتر", NotificationManager.IMPORTANCE_HIGH).apply {
            description = "متن، عکس و فایلی که از وینکِ کامپیوتر می‌رسد"
        })
    }

    const val EXTRA_CHAT = "app.wink.phone.OPEN_CHAT"

    /** Opens Wink on the chat tab (MainActivity is singleTask: an open copy gets onNewIntent). */
    fun openApp(ctx: Context, req: Int = 0): PendingIntent = PendingIntent.getActivity(
        ctx, req,
        Intent(ctx, MainActivity::class.java)
            .setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
            .putExtra(EXTRA_CHAT, true)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    /** Whether a message notification can show at all: the app's notifications (POST_NOTIFICATIONS
     *  on Android 13+, or the app switch in system settings) and the messages channel are on. */
    fun canShow(ctx: Context): Boolean {
        val nmc = NotificationManagerCompat.from(ctx)
        if (!nmc.areNotificationsEnabled()) return false
        if (Build.VERSION.SDK_INT >= 26) {
            val ch = ctx.getSystemService(NotificationManager::class.java).getNotificationChannel(CH_MSG)
            if (ch != null && ch.importance == NotificationManager.IMPORTANCE_NONE) return false
        }
        return true
    }

    /** A message from the PC: one chat notification that collects what arrived while the app was away. */
    fun incoming(ctx: Context, text: String) {
        if (Engine.visible || !Engine.prefs.notify) return
        val pc = Engine.pcName.value.ifEmpty { "کامپیوتر" }
        synchronized(unread) {
            unread += text.take(300)
            while (unread.size > 8) unread.removeAt(0)
        }
        val me = Person.Builder().setName("من").build()
        val them = Person.Builder().setName(pc).build()
        val style = NotificationCompat.MessagingStyle(me)
        val now = System.currentTimeMillis()
        synchronized(unread) { unread.forEachIndexed { i, t -> style.addMessage(t, now - (unread.size - i) * 1000L, them) } }
        val n = NotificationCompat.Builder(ctx, CH_MSG)
            .setSmallIcon(R.drawable.ic_stat)
            .setStyle(style)
            .setContentTitle(pc)
            .setContentText(text.take(200))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setContentIntent(openApp(ctx, ID_MSG))
            .setAutoCancel(true)
            .setDefaults(NotificationCompat.DEFAULT_ALL)
            .setOnlyAlertOnce(false)
            .setNumber(synchronized(unread) { unread.size })
            .build()
        try { NotificationManagerCompat.from(ctx).notify(ID_MSG, n) } catch (_: SecurityException) {}
    }

    /** The app came to the front: what was unread is read now. */
    fun clear(ctx: Context) {
        synchronized(unread) { unread.clear() }
        try { NotificationManagerCompat.from(ctx).cancel(ID_MSG) } catch (_: Exception) {}
    }
}
