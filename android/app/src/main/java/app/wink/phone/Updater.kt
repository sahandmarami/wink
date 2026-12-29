package app.wink.phone

import android.content.Context
import android.os.Build
import androidx.core.content.pm.PackageInfoCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

/**
 * The in-app update. latest.json (the same file Wink for Windows reads) carries an "apk" block:
 *   {"version":"2.8.0","code":42,"sha256":"…","size":…,"url":"…","urls":[…],"arm64":{"sha256","size","url","urls"}}
 * It is read from jsDelivr first (reachable in Iran), then GitHub. The APK is downloaded from the
 * mirrors in turn, its SHA-256 must match, and it is installed in place (same signing key).
 */
object Updater {
    sealed class St {
        object Idle : St()
        object Checking : St()
        object UpToDate : St()
        data class Available(val version: String, val code: Long, val size: Long) : St()
        data class Downloading(val p: Int) : St()
        object Installing : St()
        data class Failed(val why: String) : St()
    }

    val state = MutableStateFlow<St>(St.Idle)
    private var found: JSONObject? = null

    private val http = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .callTimeout(15, TimeUnit.MINUTES)
        .build()

    private const val REPO = "sahandmarami/wink"
    private fun latestUrls(): List<String> {
        val t = System.currentTimeMillis()
        return listOf("cdn", "fastly", "gcore").map { "https://$it.jsdelivr.net/gh/$REPO@dist/latest.json?t=$t" } +
            listOf("https://github.com/$REPO/releases/latest/download/latest.json", "https://raw.githubusercontent.com/$REPO/dist/latest.json?t=$t")
    }

    fun currentCode(ctx: Context): Long = try {
        PackageInfoCompat.getLongVersionCode(ctx.packageManager.getPackageInfo(ctx.packageName, 0))
    } catch (e: Exception) { 0 }

    fun currentName(ctx: Context): String = try {
        ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName ?: ""
    } catch (e: Exception) { "" }

    private fun get(url: String): String? = try {
        http.newCall(Request.Builder().url(url).header("Cache-Control", "no-cache").build()).execute().use { r ->
            if (r.isSuccessful) r.body?.string() else null
        }
    } catch (e: Exception) { null }

    /** Looks for a newer APK. `quiet` = from the background worker: only a notification-free state change. */
    suspend fun check(ctx: Context, quiet: Boolean = false): St = withContext(Dispatchers.IO) {
        if (!quiet) state.value = St.Checking
        var best: JSONObject? = null
        var answered = 0
        for (u in latestUrls()) {
            val text = get(u) ?: continue
            val apk = try { JSONObject(text).optJSONObject("apk") } catch (e: Exception) { null } ?: continue
            answered++
            val prev = best
            if (prev == null || apk.optLong("code") > prev.optLong("code")) best = apk
            if ((best?.optLong("code") ?: 0L) > currentCode(ctx) || answered >= 2) break
        }
        val b = best
        Engine.prefs.lastUpdateCheck = System.currentTimeMillis()
        val r = when {
            b == null -> if (quiet) state.value else St.Failed("به سرور به‌روزرسانی نرسیدم")
            b.optLong("code") > currentCode(ctx) -> {
                found = b
                St.Available(b.optString("version"), b.optLong("code"), pick(b).optLong("size"))
            }
            else -> if (quiet && state.value !is St.Idle) state.value else St.UpToDate
        }
        state.value = r
        r
    }

    /** arm64 phones get the smaller arm64 APK when the release has one. */
    private fun pick(apk: JSONObject): JSONObject {
        val arm = apk.optJSONObject("arm64")
        return if (arm != null && Build.SUPPORTED_ABIS.contains("arm64-v8a")) arm else apk
    }

    /** Downloads, verifies and hands the APK to the installer. */
    suspend fun install(ctx: Context) = withContext(Dispatchers.IO) {
        val apk = found ?: run { check(ctx); found } ?: return@withContext
        val v = pick(apk)
        val want = v.optString("sha256").lowercase()
        val urls = mutableListOf<String>()
        v.optJSONArray("urls")?.let { a -> for (i in 0 until a.length()) urls += a.getString(i) }
        v.optString("url").takeIf { it.isNotBlank() }?.let { urls += it }
        val dir = File(ctx.cacheDir, "update").apply { mkdirs(); listFiles()?.forEach { it.delete() } }
        val out = File(dir, "Wink-Phone-${apk.optLong("code")}.apk")
        var ok = false
        for (u in urls.distinct()) {
            state.value = St.Downloading(0)
            try {
                http.newCall(Request.Builder().url(u).build()).execute().use { r ->
                    if (!r.isSuccessful) return@use
                    val body = r.body ?: return@use
                    val total = body.contentLength().takeIf { it > 0 } ?: v.optLong("size", -1)
                    val md = MessageDigest.getInstance("SHA-256")
                    out.outputStream().use { o ->
                        val input = body.byteStream()
                        val buf = ByteArray(128 * 1024)
                        var got = 0L
                        var last = 0L
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            o.write(buf, 0, n); md.update(buf, 0, n); got += n
                            val now = System.currentTimeMillis()
                            if (total > 0 && now - last > 250) { last = now; state.value = St.Downloading((got * 100 / total).toInt().coerceIn(0, 100)) }
                        }
                    }
                    ok = Crypto.hex(md.digest()) == want
                }
            } catch (_: Exception) {}
            if (ok) break
        }
        if (!ok) { state.value = St.Failed("دانلود نشد یا فایل سالم نبود — دوباره امتحان کن"); return@withContext }
        if (!Installer.canInstall(ctx)) {
            state.value = St.Failed("اول اجازه‌ی نصب از Wink را بده، بعد دوباره «نصب» را بزن")
            withContext(Dispatchers.Main) { Installer.askPermission(ctx) }
            return@withContext
        }
        state.value = St.Installing
        if (!Installer.install(ctx, listOf(out), "update", "Wink")) state.value = St.Failed("نصب شروع نشد")
    }
}
