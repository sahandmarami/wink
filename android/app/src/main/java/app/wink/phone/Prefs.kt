package app.wink.phone

import android.content.Context
import android.content.SharedPreferences
import org.json.JSONArray
import org.json.JSONObject

/** What the pairing QR carries (built by Wink's phone::qr). */
data class Pairing(
    val token: String,
    val chat: Long,
    val key: ByteArray,
    val secret: String,
    val ips: List<String>,
    val port: Int,
    val pcName: String,
) {
    val pairId: String get() = Crypto.sha256Hex(secret.toByteArray()).substring(0, 8)

    companion object {
        fun parse(text: String): Pairing? {
            return try {
                val o = JSONObject(text.trim())
                if (o.optInt("w") != 1) return null
                val key = Crypto.unb64(o.getString("k")) ?: return null
                if (key.size != 32) return null
                val ips = mutableListOf<String>()
                o.optJSONArray("i")?.let { a -> for (i in 0 until a.length()) ips += a.getString(i) }
                Pairing(o.getString("t"), o.getLong("c"), key, o.getString("s"), ips, o.optInt("p", 47821), o.optString("n", "PC"))
            } catch (e: Exception) {
                null
            }
        }
    }

    fun toJson(): String = JSONObject().apply {
        put("w", 1); put("t", token); put("c", chat); put("k", Crypto.b64(key)); put("s", secret)
        put("i", JSONArray(ips)); put("p", port); put("n", pcName)
    }.toString()
}

class Prefs(ctx: Context) {
    val sp: SharedPreferences = ctx.getSharedPreferences("wink", Context.MODE_PRIVATE)

    var pairing: Pairing?
        get() = sp.getString("pairing", null)?.let { Pairing.parse(it) }
        set(v) { sp.edit().putString("pairing", v?.toJson()).apply() }

    // phone → PC chain
    var epoch: String
        get() = sp.getString("epoch", "") ?: ""
        set(v) { sp.edit().putString("epoch", v).apply() }
    var outSeq: Long
        get() = sp.getLong("outSeq", 0)
        set(v) { sp.edit().putLong("outSeq", v).apply() }
    var outManifest: String
        get() = sp.getString("outManifest", "") ?: ""
        set(v) { sp.edit().putString("outManifest", v).apply() }
    var outAcked: Long
        get() = sp.getLong("outAcked", 0)
        set(v) { sp.edit().putLong("outAcked", v).apply() }
    /** [{s, id, mids:[..]}] — chunk/manifest messages to delete once the PC acks seq s. */
    var pending: JSONArray
        get() = try { JSONArray(sp.getString("pending", "[]")) } catch (e: Exception) { JSONArray() }
        set(v) { sp.edit().putString("pending", v.toString()).apply() }

    // PC → phone chain
    var inSeq: Long
        get() = sp.getLong("inSeq", 0)
        set(v) { sp.edit().putLong("inSeq", v).apply() }
    var inEpoch: String
        get() = sp.getString("inEpoch", "") ?: ""
        set(v) { sp.edit().putString("inEpoch", v).apply() }
    var lanAfter: Long
        get() = sp.getLong("lanAfter", 0)
        set(v) { sp.edit().putLong("lanAfter", v).apply() }
    var lastIp: String
        get() = sp.getString("lastIp", "") ?: ""
        set(v) { sp.edit().putString("lastIp", v).apply() }

    /** Instant delivery in the background: keeps a foreground service (on a silent, minimum-importance
     *  channel the user can hide) with a live connection to the PC. 2.8.0 had it off by default and
     *  relied on WorkManager alone (≥15 min, often hours on Samsung), so PC messages never seemed to
     *  notify. 2.8.1: on by default (new key, so 2.8.0's default-off does not carry over). */
    var keepAlive: Boolean
        get() = sp.getBoolean("instant3", true)
        set(v) { sp.edit().putBoolean("instant3", v).apply() }
    /** The user closed the "remove the battery limit" hint in the chat. */
    var batteryHintClosed: Boolean
        get() = sp.getBoolean("batteryHintClosed", false)
        set(v) { sp.edit().putBoolean("batteryHintClosed", v).apply() }

    // look
    var palette: Int
        get() = sp.getInt("palette", 1)
        set(v) { sp.edit().putInt("palette", v).apply() }
    /** "system" | "dark" | "light" */
    var mode: String
        get() = sp.getString("mode", "system") ?: "system"
        set(v) { sp.edit().putString("mode", v).apply() }
    var wallpaper: Boolean
        get() = sp.getBoolean("wallpaper", true)
        set(v) { sp.edit().putBoolean("wallpaper", v).apply() }
    var notify: Boolean
        get() = sp.getBoolean("notify", true)
        set(v) { sp.edit().putBoolean("notify", v).apply() }
    var autoUpdate: Boolean
        get() = sp.getBoolean("autoUpdate", true)
        set(v) { sp.edit().putBoolean("autoUpdate", v).apply() }
    var lastUpdateCheck: Long
        get() = sp.getLong("lastUpdateCheck", 0)
        set(v) { sp.edit().putLong("lastUpdateCheck", v).apply() }

    var seen: List<String>
        get() = (sp.getString("seen", "") ?: "").split(',').filter { it.isNotBlank() }
        set(v) { sp.edit().putString("seen", v.takeLast(400).joinToString(",")).apply() }

    fun resetForPairing(p: Pairing) {
        sp.edit()
            .putString("pairing", p.toJson())
            .putString("epoch", Crypto.randomHex(4))
            .putLong("outSeq", 0).putString("outManifest", "").putLong("outAcked", 0).putString("pending", "[]")
            .putLong("inSeq", 0).putString("inEpoch", "").putLong("lanAfter", 0).putString("lastIp", "")
            .apply()
    }
}
