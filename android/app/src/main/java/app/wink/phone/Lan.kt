package app.wink.phone

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okio.BufferedSink
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.URLEncoder
import java.util.concurrent.TimeUnit

/** The direct road: Wink's little HTTP server on the same network (phone.rs, port 47821). */
class Lan(private val ctx: Context, private val p: Pairing) {
    private val quick = OkHttpClient.Builder().connectTimeout(1200, TimeUnit.MILLISECONDS).readTimeout(3, TimeUnit.SECONDS).build()
    private val bulk = OkHttpClient.Builder().connectTimeout(3, TimeUnit.SECONDS).readTimeout(60, TimeUnit.SECONDS).writeTimeout(60, TimeUnit.SECONDS).build()
    private val longPoll = OkHttpClient.Builder().connectTimeout(3, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).build()

    private fun auth(method: String, target: String): String {
        val ts = System.currentTimeMillis().toString()
        return ts + "." + Crypto.hmacHex(p.secret, "$ts|$method|$target")
    }

    private fun req(base: String, method: String, target: String, body: RequestBody? = null): Request =
        Request.Builder().url(base + target).header("X-Wink-Auth", auth(method, target))
            .method(method, body ?: if (method == "POST") ByteArray(0).toRequestBody(null) else null).build()

    fun ping(base: String): Boolean = try {
        quick.newCall(req(base, "GET", "/w/ping")).execute().use { it.isSuccessful && JSONObject(it.body!!.string()).optBoolean("ok") }
    } catch (e: Exception) {
        false
    }

    /** The PC's address: the one that worked last, the QR's IPs, then a UDP shout on the network. */
    fun find(lastIp: String): String? {
        if (!onLocalNetwork()) return null
        val tried = mutableSetOf<String>()
        for (ip in listOf(lastIp) + p.ips) {
            if (ip.isBlank() || !tried.add(ip)) continue
            val base = "http://$ip:${p.port}"
            if (ping(base)) return base
        }
        return discover()?.let { (ip, port) -> "http://$ip:$port".takeIf { ping(it) } }
    }

    /** Wi-Fi or Ethernet up (a carrier's 10.x address on mobile data is not "the same network"). */
    private fun onLocalNetwork(): Boolean = try {
        val cm = ctx.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        @Suppress("DEPRECATION")
        cm.allNetworks.any { n ->
            val c = cm.getNetworkCapabilities(n)
            c != null && (c.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || c.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET))
        }
    } catch (e: Exception) {
        true
    }

    private fun discover(): Pair<String, Int>? {
        val wifi = ctx.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
        val lock = wifi?.createMulticastLock("wink")?.apply { setReferenceCounted(false); acquire() }
        try {
            DatagramSocket().use { s ->
                s.broadcast = true
                s.soTimeout = 700
                val msg = "WINK?${p.pairId}".toByteArray()
                val targets = mutableListOf<InetAddress>(InetAddress.getByName("255.255.255.255"))
                NetworkInterface.getNetworkInterfaces().toList().forEach { ni ->
                    ni.interfaceAddresses.forEach { ia -> ia.broadcast?.let { targets += it } }
                }
                repeat(2) {
                    targets.forEach { t -> try { s.send(DatagramPacket(msg, msg.size, t, 47822)) } catch (_: Exception) {} }
                    val buf = ByteArray(512)
                    val end = System.currentTimeMillis() + 900
                    while (System.currentTimeMillis() < end) {
                        try {
                            val pk = DatagramPacket(buf, buf.size)
                            s.receive(pk)
                            val o = JSONObject(String(pk.data, 0, pk.length))
                            if (o.optInt("wink") == 1 && o.optString("pid") == p.pairId) {
                                return (pk.address.hostAddress ?: continue) to o.optInt("port", p.port)
                            }
                        } catch (_: Exception) {
                        }
                    }
                }
            }
        } catch (_: Exception) {
        } finally {
            try { lock?.release() } catch (_: Exception) {}
        }
        return null
    }

    private fun enc(s: String) = URLEncoder.encode(s, "UTF-8").replace("+", "%20")

    /** Sends one item; the body streams from `open()` with progress. True when the PC confirmed it. */
    fun sendItem(base: String, id: String, kind: String, name: String, mime: String, size: Long, at: Long,
                 open: () -> InputStream, progress: (Long) -> Unit): Boolean {
        val target = "/w/item?id=$id&k=$kind&n=${enc(name)}&mm=${enc(mime)}&z=$size&at=$at"
        val body = object : RequestBody() {
            override fun contentType() = "application/octet-stream".toMediaType()
            override fun contentLength() = size
            override fun writeTo(sink: BufferedSink) {
                open().use { input ->
                    val buf = ByteArray(256 * 1024)
                    var sent = 0L
                    while (true) {
                        val r = input.read(buf)
                        if (r < 0) break
                        sink.write(buf, 0, r)
                        sent += r
                        progress(sent)
                    }
                    if (sent != size) throw IOException("size changed")
                }
            }
        }
        return bulk.newCall(req(base, "POST", target, body)).execute().use { it.isSuccessful && JSONObject(it.body!!.string()).optBoolean("ok") }
    }

    fun sendText(base: String, id: String, kind: String, text: String, at: Long): Boolean {
        val bytes = text.toByteArray()
        return sendItem(base, id, kind, "", "text/plain", bytes.size.toLong(), at, { bytes.inputStream() }, {})
    }

    /** Long-poll for what the PC queued for us. */
    fun poll(base: String, after: Long): List<JSONObject> {
        longPoll.newCall(req(base, "GET", "/w/poll?after=$after")).execute().use { r ->
            if (!r.isSuccessful) throw IOException("poll ${r.code}")
            val a: JSONArray = JSONObject(r.body!!.string()).optJSONArray("items") ?: JSONArray()
            return (0 until a.length()).map { a.getJSONObject(it) }
        }
    }

    fun download(base: String, id: String, out: OutputStream, progress: (Long) -> Unit): Long {
        bulk.newCall(req(base, "GET", "/w/file?id=$id")).execute().use { r ->
            if (!r.isSuccessful) throw IOException("file ${r.code}")
            val input = r.body!!.byteStream()
            val buf = ByteArray(256 * 1024)
            var got = 0L
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                out.write(buf, 0, n)
                got += n
                progress(got)
            }
            return got
        }
    }

    fun ack(base: String, id: String) = try {
        quick.newCall(req(base, "POST", "/w/ack?id=$id")).execute().use { it.isSuccessful }
    } catch (e: Exception) {
        false
    }
}
