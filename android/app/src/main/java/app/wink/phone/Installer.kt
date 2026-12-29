package app.wink.phone

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.widget.Toast
import androidx.core.content.IntentCompat
import kotlinx.coroutines.flow.MutableStateFlow
import java.io.File

/**
 * Installs APKs through a PackageInstaller session. Used twice:
 *  - the in-app update (one APK, signed with the same key, so it replaces the installed Wink in place);
 *  - the share section: an app that arrived from another phone as a base APK plus its split APKs is
 *    written into ONE session, so Android installs it as one app (the old "several files that cannot be
 *    installed" problem of split apps).
 * Android asks the user to confirm each install; the receiver opens that confirmation.
 */
object Installer {
    const val ACTION = "app.wink.phone.INSTALL_STATUS"

    /** sessionId → what it installs (for messages), and the last result per tag. */
    val results = MutableStateFlow<Map<String, String>>(emptyMap())   // tag → "pending" | "ok" | "failed: why"

    fun canInstall(ctx: Context): Boolean = Build.VERSION.SDK_INT < 26 || ctx.packageManager.canRequestPackageInstalls()

    fun askPermission(ctx: Context) {
        try {
            ctx.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${ctx.packageName}")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (_: Exception) {
            Toast.makeText(ctx, "از تنظیمات اجازه‌ی «نصب برنامه‌های ناشناس» را برای Wink روشن کن", Toast.LENGTH_LONG).show()
        }
    }

    private fun set(tag: String, v: String) { results.value = results.value + (tag to v) }

    /** Writes every APK into one session and commits it. Returns false when it could not even start. */
    fun install(ctx: Context, apks: List<File>, tag: String, label: String): Boolean {
        if (apks.isEmpty()) return false
        val pi = ctx.packageManager.packageInstaller
        return try {
            val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
            params.setSize(apks.sumOf { it.length() })
            if (Build.VERSION.SDK_INT >= 26) params.setInstallReason(android.content.pm.PackageManager.INSTALL_REASON_USER)
            val id = pi.createSession(params)
            pi.openSession(id).use { s ->
                apks.forEachIndexed { i, f ->
                    s.openWrite("${i}_" + f.name.replace(Regex("[^A-Za-z0-9._-]"), "_"), 0, f.length()).use { out ->
                        f.inputStream().use { it.copyTo(out, 256 * 1024) }
                        s.fsync(out)
                    }
                }
                val intent = Intent(ctx, InstallReceiver::class.java).setAction(ACTION).putExtra("tag", tag).putExtra("label", label)
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
                val p = PendingIntent.getBroadcast(ctx, id, intent, flags)
                set(tag, "pending")
                s.commit(p.intentSender)
            }
            true
        } catch (e: Exception) {
            set(tag, "failed: " + (e.message ?: "error"))
            false
        }
    }

    internal fun onResult(ctx: Context, intent: Intent) {
        val tag = intent.getStringExtra("tag") ?: ""
        val label = intent.getStringExtra("label") ?: "برنامه"
        when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, -999)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirm = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)
                if (confirm != null) {
                    confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    try { ctx.startActivity(confirm) } catch (e: Exception) { set(tag, "failed: " + (e.message ?: "confirm")) }
                }
            }
            PackageInstaller.STATUS_SUCCESS -> {
                set(tag, "ok")
                Toast.makeText(ctx, "$label نصب شد ✓", Toast.LENGTH_SHORT).show()
            }
            else -> {
                val msg = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: ""
                val why = when (status) {
                    PackageInstaller.STATUS_FAILURE_ABORTED -> "لغو شد"
                    PackageInstaller.STATUS_FAILURE_CONFLICT -> "با نسخه‌ی نصب‌شده جور نیست (امضای دیگر یا نسخه‌ی جدیدتر)"
                    PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> "با این گوشی سازگار نیست"
                    PackageInstaller.STATUS_FAILURE_STORAGE -> "جای خالی کافی نیست"
                    PackageInstaller.STATUS_FAILURE_INVALID -> "فایل‌ها ناقص یا خراب‌اند"
                    PackageInstaller.STATUS_FAILURE_BLOCKED -> "گوشی جلوی نصب را گرفت"
                    else -> "نصب نشد"
                }
                set(tag, "failed: $why")
                if (status != PackageInstaller.STATUS_FAILURE_ABORTED) Toast.makeText(ctx, "$label: $why ${msg.take(80)}", Toast.LENGTH_LONG).show()
            }
        }
    }
}

class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Installer.ACTION) Installer.onResult(context, intent)
    }
}
