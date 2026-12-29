package app.wink.phone

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.net.wifi.WifiConfiguration
import android.net.wifi.WifiManager
import android.net.wifi.WifiNetworkSpecifier
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import androidx.core.content.ContextCompat
import androidx.core.graphics.drawable.toBitmap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.io.InputStream
import java.net.Inet4Address
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket
import kotlin.coroutines.resume

/**
 * Phone-to-phone share (Xender / SHAREit style): apps, photos, videos and files between two phones,
 * straight over Wi-Fi with no internet.
 *
 * The RECEIVER opens a local-only hotspot (or, on the same Wi-Fi, just its own address) and shows a QR:
 *   {"x":1,"t":token,"p":port,"i":[ips],"s":ssid,"k":passphrase,"n":device}
 * The SENDER scans it, joins that hotspot (or reaches the IP on the shared Wi-Fi), and streams:
 *   "WNKS1" | int len | header JSON {t, n, items:[{id,kind,label,pkg,ver,parts:[{name,size,mime}]}]}
 *   then every part's bytes in order. The receiver answers one byte per item (1 = saved).
 * An app travels as its base APK plus ALL its split APKs (no data — Android does not allow reading
 * another app's data without root). The receiver installs those files together in one PackageInstaller
 * session, so a split app never turns into several files that cannot be installed.
 */
object Share {
    const val PORT = 47830
    private const val MAGIC = "WNKS1"

    data class Part(val name: String, val size: Long, val src: String, val mime: String = "")
    data class Item(val id: String, val kind: String, val label: String, val parts: List<Part>,
                    val pkg: String = "", val ver: String = "", val thumb: String = "") {
        val size: Long get() = parts.sumOf { it.size }
    }
    /** One row of the transfer screen. state: wait | go | done | failed | installing | installed */
    data class Xfer(val id: String, val kind: String, val label: String, val size: Long, val done: Long = 0,
                    val state: String = "wait", val pkg: String = "", val files: List<String> = emptyList(), val why: String = "",
                    val uri: String = "")

    /** What the user picked to send. */
    val selected = MutableStateFlow<List<Item>>(emptyList())
    /** idle | hosting | waiting-peer | connecting | sending | receiving | done | failed */
    val phase = MutableStateFlow("idle")
    val message = MutableStateFlow("")
    val qr = MutableStateFlow<String?>(null)
    val peer = MutableStateFlow("")
    val xfers = MutableStateFlow<List<Xfer>>(emptyList())
    val speed = MutableStateFlow(0L) // bytes per second
    val busy = MutableStateFlow(0)

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var server: ServerSocket? = null
    private var hotspot: WifiManager.LocalOnlyHotspotReservation? = null
    private var netCb: ConnectivityManager.NetworkCallback? = null
    private var job: Job? = null
    private var token = ""

    fun toggle(item: Item) {
        val cur = selected.value
        selected.value = if (cur.any { it.id == item.id }) cur.filter { it.id != item.id } else cur + item
    }
    fun isSelected(id: String) = selected.value.any { it.id == id }
    fun clearSelection() { selected.value = emptyList() }

    private fun upd(id: String, f: (Xfer) -> Xfer) { xfers.value = xfers.value.map { if (it.id == id) f(it) else it } }
    private fun device() = (Build.MANUFACTURER.replaceFirstChar { it.uppercase() } + " " + Build.MODEL).trim()

    // ------------------------------------------------------------ what can be sent
    data class AppInfo(val pkg: String, val label: String, val ver: String, val size: Long, val icon: Bitmap?, val files: List<File>)

    /** Apps with a launcher icon, except Wink itself; each with its base + split APK files. */
    fun loadApps(ctx: Context): List<AppInfo> {
        val pm = ctx.packageManager
        val launch = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        @Suppress("DEPRECATION")
        val acts = if (Build.VERSION.SDK_INT >= 33) pm.queryIntentActivities(launch, PackageManager.ResolveInfoFlags.of(0)) else pm.queryIntentActivities(launch, 0)
        val seen = HashSet<String>()
        val out = mutableListOf<AppInfo>()
        for (r in acts) {
            val pkg = r.activityInfo?.packageName ?: continue
            if (pkg == ctx.packageName || !seen.add(pkg)) continue
            try {
                @Suppress("DEPRECATION")
                val pi = if (Build.VERSION.SDK_INT >= 33) pm.getPackageInfo(pkg, PackageManager.PackageInfoFlags.of(0)) else pm.getPackageInfo(pkg, 0)
                val ai: ApplicationInfo = pi.applicationInfo ?: continue
                val system = (ai.flags and ApplicationInfo.FLAG_SYSTEM) != 0 && (ai.flags and ApplicationInfo.FLAG_UPDATED_SYSTEM_APP) == 0
                if (system) continue
                val files = (listOf(ai.sourceDir) + (ai.splitSourceDirs?.toList() ?: emptyList())).filterNotNull().map { File(it) }.filter { it.canRead() }
                if (files.isEmpty()) continue
                val icon = try { ai.loadIcon(pm).toBitmap(96, 96) } catch (e: Exception) { null }
                out += AppInfo(pkg, ai.loadLabel(pm).toString(), pi.versionName ?: "", files.sumOf { it.length() }, icon, files)
            } catch (_: Exception) {}
        }
        return out.sortedBy { it.label.lowercase() }
    }

    fun appItem(a: AppInfo): Item {
        val parts = a.files.mapIndexed { i, f ->
            val n = if (i == 0) "base.apk" else f.name
            Part(n, f.length(), f.absolutePath, "application/vnd.android.package-archive")
        }
        return Item("app:" + a.pkg, "app", a.label, parts, a.pkg, a.ver)
    }

    data class Media(val uri: Uri, val name: String, val size: Long, val mime: String, val video: Boolean, val date: Long)

    /** Photos or videos from MediaStore, newest first (needs the media permission). */
    fun loadMedia(ctx: Context, video: Boolean, limit: Int = 600): List<Media> {
        val col = if (video) MediaStore.Video.Media.EXTERNAL_CONTENT_URI else MediaStore.Images.Media.EXTERNAL_CONTENT_URI
        val proj = arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.SIZE, MediaStore.MediaColumns.MIME_TYPE, MediaStore.MediaColumns.DATE_ADDED)
        val out = mutableListOf<Media>()
        try {
            ctx.contentResolver.query(col, proj, null, null, MediaStore.MediaColumns.DATE_ADDED + " DESC")?.use { c ->
                val iId = c.getColumnIndexOrThrow(MediaStore.MediaColumns._ID)
                val iName = c.getColumnIndexOrThrow(MediaStore.MediaColumns.DISPLAY_NAME)
                val iSize = c.getColumnIndexOrThrow(MediaStore.MediaColumns.SIZE)
                val iMime = c.getColumnIndexOrThrow(MediaStore.MediaColumns.MIME_TYPE)
                val iDate = c.getColumnIndexOrThrow(MediaStore.MediaColumns.DATE_ADDED)
                while (c.moveToNext() && out.size < limit) {
                    val id = c.getLong(iId)
                    out += Media(Uri.withAppendedPath(col, id.toString()), c.getString(iName) ?: "media", c.getLong(iSize), c.getString(iMime) ?: (if (video) "video/mp4" else "image/jpeg"), video, c.getLong(iDate))
                }
            }
        } catch (_: Exception) {}
        return out
    }

    fun mediaItem(m: Media) = Item("m:" + m.uri, if (m.video) "video" else "photo", m.name, listOf(Part(m.name, m.size, m.uri.toString(), m.mime)), thumb = m.uri.toString())

    fun fileItem(ctx: Context, uri: Uri): Item {
        val info = Files.info(ctx, uri)
        return Item("f:$uri", "file", info.name, listOf(Part(info.name, info.size, uri.toString(), info.mime)))
    }

    // ------------------------------------------------------------ the receiver: hotspot + server + QR
    private fun ipv4s(): List<String> = try {
        NetworkInterface.getNetworkInterfaces().toList()
            .filter { it.isUp && !it.isLoopback }
            .flatMap { ni -> ni.inetAddresses.toList().filterIsInstance<Inet4Address>().map { ni.name to it.hostAddress } }
            .filter { (_, a) -> a != null && (a.startsWith("192.168.") || a.startsWith("10.") || a.startsWith("172.")) }
            // hotspot interfaces first (ap0, swlan0, wlan1…), then the normal Wi-Fi
            .sortedBy { (n, _) -> if (n.startsWith("ap") || n.startsWith("swlan") || n == "wlan1" || n.startsWith("softap")) 0 else 1 }
            .mapNotNull { it.second }
            .distinct()
    } catch (e: Exception) { emptyList() }

    private fun makeQr(ssid: String, pass: String) {
        qr.value = JSONObject().put("x", 1).put("t", token).put("p", server?.localPort ?: PORT)
            .put("i", JSONArray(ipv4s())).put("s", ssid).put("k", pass).put("n", device()).toString()
    }

    /** Starts receiving: server first (works on a shared Wi-Fi at once), then the hotspot when allowed. */
    @SuppressLint("MissingPermission")
    @Suppress("DEPRECATION")
    fun startReceive(ctx: Context, withHotspot: Boolean) {
        stop(ctx)
        token = Crypto.randomHex(6)
        xfers.value = emptyList()
        phase.value = "hosting"
        message.value = "در حال آماده‌سازی…"
        try {
            server = ServerSocket().apply { reuseAddress = true; bind(InetSocketAddress(PORT)) }
        } catch (e: Exception) {
            server = try { ServerSocket(0) } catch (e2: Exception) { null }
        }
        if (server == null) { phase.value = "failed"; message.value = "باز کردن درگاه شبکه ممکن نشد"; return }
        makeQr("", "")
        job = scope.launch { serve(ctx) }
        if (withHotspot && Build.VERSION.SDK_INT >= 26) {
            val wifi = ctx.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            try {
                wifi.startLocalOnlyHotspot(object : WifiManager.LocalOnlyHotspotCallback() {
                    override fun onStarted(reservation: WifiManager.LocalOnlyHotspotReservation) {
                        hotspot = reservation
                        var ssid = ""; var pass = ""
                        if (Build.VERSION.SDK_INT >= 30) {
                            val c = reservation.softApConfiguration
                            ssid = (if (Build.VERSION.SDK_INT >= 33) c.wifiSsid?.toString() else c.ssid) ?: ""
                            pass = c.passphrase ?: ""
                        } else {
                            val c = reservation.wifiConfiguration
                            ssid = c?.SSID ?: ""
                            pass = c?.preSharedKey ?: ""
                        }
                        ssid = ssid.trim('"')
                        scope.launch {
                            delay(1200) // the hotspot interface gets its address a moment later
                            makeQr(ssid, pass)
                            if (phase.value == "hosting") message.value = "گوشیِ فرستنده این کد را اسکن کند"
                        }
                    }
                    override fun onFailed(reason: Int) {
                        message.value = "هات‌اسپات باز نشد (کد $reason) — هر دو گوشی را به یک وای‌فای وصل کن و همین کد را اسکن کن"
                    }
                    override fun onStopped() { hotspot = null }
                }, Handler(Looper.getMainLooper()))
            } catch (e: Exception) {
                message.value = "هات‌اسپات در دسترس نیست — هر دو گوشی را به یک وای‌فای وصل کن"
            }
        } else {
            message.value = "هر دو گوشی روی یک وای‌فای باشند و فرستنده این کد را اسکن کند"
        }
    }

    private suspend fun serve(ctx: Context) {
        val ss = server ?: return
        while (true) {
            val s = try { ss.accept() } catch (e: Exception) { break }
            try { receive(ctx, s) } catch (e: Exception) {
                if (phase.value == "receiving") { phase.value = "failed"; message.value = "اتصال قطع شد: ${e.message ?: ""}" }
            } finally { try { s.close() } catch (_: Exception) {} }
        }
    }

    private suspend fun receive(ctx: Context, s: Socket) {
        s.soTimeout = 60_000
        s.receiveBufferSize = 1 shl 20
        val inp = DataInputStream(s.getInputStream().buffered(256 * 1024))
        val out = DataOutputStream(s.getOutputStream())
        val magic = ByteArray(5); inp.readFully(magic)
        if (String(magic) != MAGIC) return
        val len = inp.readInt()
        if (len <= 0 || len > 4_000_000) return
        val hb = ByteArray(len); inp.readFully(hb)
        val h = JSONObject(String(hb))
        if (h.optString("t") != token) { out.writeByte(0); out.flush(); return }
        out.writeByte(1); out.flush()
        peer.value = h.optString("n", "گوشی")
        val items = h.optJSONArray("items") ?: JSONArray()
        val list = (0 until items.length()).map { items.getJSONObject(it) }
        xfers.value = xfers.value + list.map { o ->
            val parts = o.optJSONArray("parts") ?: JSONArray()
            Xfer(o.optString("id") + "@" + System.nanoTime(), o.optString("kind"), o.optString("label"),
                (0 until parts.length()).sumOf { parts.getJSONObject(it).optLong("size") }, pkg = o.optString("pkg"))
        }
        val rows = xfers.value.takeLast(list.size)
        phase.value = "receiving"; message.value = "در حال دریافت از ${peer.value}"
        busy.value = busy.value + 1
        Engine.startService()
        val inbox = File(ctx.filesDir, "share_in").apply { mkdirs() }
        var bytes = 0L; var t0 = System.currentTimeMillis()
        try {
            for ((k, o) in list.withIndex()) {
                val row = rows[k]
                upd(row.id) { it.copy(state = "go") }
                val parts = o.optJSONArray("parts") ?: JSONArray()
                val kind = o.optString("kind")
                val saved = mutableListOf<String>()
                var done = 0L
                var uriOut = ""
                val dir = File(inbox, row.id.replace(Regex("[^A-Za-z0-9._-]"), "_")).apply { mkdirs() }
                for (j in 0 until parts.length()) {
                    val p = parts.getJSONObject(j)
                    val size = p.optLong("size")
                    val name = Files.clean(p.optString("name", "file"))
                    val buf = ByteArray(256 * 1024)
                    var left = size
                    if (kind == "app") {
                        val f = File(dir, if (name.endsWith(".apk")) name else "$name.apk")
                        f.outputStream().use { fo ->
                            while (left > 0) {
                                val n = inp.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
                                if (n < 0) throw IllegalStateException("short")
                                fo.write(buf, 0, n); left -= n; done += n; bytes += n
                                tick(row.id, done, bytes, t0).let { if (it) { bytes = 0; t0 = System.currentTimeMillis() } }
                            }
                        }
                        saved += f.absolutePath
                    } else {
                        val mime = p.optString("mime").ifEmpty { Files.mimeOf(name) }
                        val (uri, os) = Files.create(ctx, name, mime)
                        try {
                            os.use { fo ->
                                while (left > 0) {
                                    val n = inp.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
                                    if (n < 0) throw IllegalStateException("short")
                                    fo.write(buf, 0, n); left -= n; done += n; bytes += n
                                    tick(row.id, done, bytes, t0).let { if (it) { bytes = 0; t0 = System.currentTimeMillis() } }
                                }
                            }
                            Files.finish(ctx, uri)
                            uriOut = uri.toString()
                        } catch (e: Exception) { Files.discard(ctx, uri); throw e }
                    }
                }
                upd(row.id) { it.copy(done = it.size, state = "done", files = saved, uri = uriOut) }
                out.writeByte(1); out.flush()
                if (kind == "app") installReceived(ctx, row.id)
            }
            phase.value = "done"; message.value = "همه رسید ✓"
        } finally {
            busy.value = busy.value - 1
            speed.value = 0
        }
    }

    /** Progress + speed, about 4 times a second. Returns true when the speed window was reset. */
    private var lastTick = 0L
    private fun tick(id: String, done: Long, windowBytes: Long, t0: Long): Boolean {
        val now = System.currentTimeMillis()
        if (now - lastTick < 250) return false
        lastTick = now
        upd(id) { it.copy(done = done) }
        val dt = now - t0
        if (dt >= 1000) { speed.value = windowBytes * 1000 / dt; return true }
        return false
    }

    /** One app = one session with all its APK files. Installs run one after another. */
    private val installQueue = ArrayDeque<String>()
    private var installing: String? = null
    fun installReceived(ctx: Context, id: String) {
        synchronized(installQueue) { if (!installQueue.contains(id) && installing != id) installQueue.addLast(id) }
        nextInstall(ctx)
    }
    private fun nextInstall(ctx: Context) {
        val id = synchronized(installQueue) { if (installing != null) return; installQueue.removeFirstOrNull()?.also { installing = it } } ?: return
        val x = xfers.value.firstOrNull { it.id == id } ?: run { installing = null; return }
        if (!Installer.canInstall(ctx)) {
            upd(id) { it.copy(state = "done", why = "اجازه‌ی نصب لازم است") }
            installing = null
            scope.launch(Dispatchers.Main) { Installer.askPermission(ctx) }
            return
        }
        upd(id) { it.copy(state = "installing", why = "") }
        val tag = "share:$id"
        if (!Installer.install(ctx, x.files.map { File(it) }, tag, x.label)) {
            upd(id) { it.copy(state = "done", why = Installer.results.value[tag] ?: "نصب نشد") }
            installing = null
            return
        }
        scope.launch {
            // wait for the result (the user confirms in Android's dialog)
            val r = withTimeoutOrNull(10 * 60_000L) {
                while (true) {
                    val v = Installer.results.value[tag]
                    if (v != null && v != "pending") return@withTimeoutOrNull v
                    delay(400)
                }
                @Suppress("UNREACHABLE_CODE") ""
            } ?: "failed: timeout"
            upd(id) { it.copy(state = if (r == "ok") "installed" else "done", why = if (r == "ok") "" else r.removePrefix("failed: ")) }
            if (r == "ok") x.files.firstOrNull()?.let { File(it).parentFile?.deleteRecursively() }
            synchronized(installQueue) { installing = null }
            nextInstall(ctx)
        }
    }

    // ------------------------------------------------------------ the sender: join + stream
    fun send(ctx: Context, qrText: String) {
        val q = try { JSONObject(qrText.trim()) } catch (e: Exception) { null }
        if (q == null || q.optInt("x") != 1) { phase.value = "failed"; message.value = "این کد مال بخش اشتراکِ وینک نیست"; return }
        val items = selected.value
        if (items.isEmpty()) { phase.value = "failed"; message.value = "اول چیزی برای ارسال انتخاب کن"; return }
        stop(ctx)
        xfers.value = items.map { Xfer(it.id, it.kind, it.label, it.size, pkg = it.pkg) }
        peer.value = q.optString("n", "گوشی")
        phase.value = "connecting"; message.value = "در حال اتصال به ${peer.value}…"
        job = scope.launch {
            busy.value = busy.value + 1
            withContext(Dispatchers.Main) { Engine.startService() }
            try {
                val sock = connect(ctx, q) ?: run { phase.value = "failed"; message.value = "به گوشیِ گیرنده وصل نشدم — نزدیک‌تر بیا و دوباره امتحان کن"; return@launch }
                sock.use { stream(ctx, it, q.optString("t"), items) }
                phase.value = "done"; message.value = "همه فرستاده شد ✓"
                clearSelection()
            } catch (e: Exception) {
                phase.value = "failed"; message.value = "ارسال قطع شد: ${e.message ?: ""}"
                xfers.value = xfers.value.map { if (it.state == "go" || it.state == "wait") it.copy(state = "failed") else it }
            } finally {
                busy.value = busy.value - 1
                speed.value = 0
                releaseNetwork(ctx)
            }
        }
    }

    private fun tryConnect(ips: List<String>, port: Int, net: Network?): Socket? {
        for (ip in ips) {
            try {
                val s = net?.socketFactory?.createSocket() ?: Socket()
                s.connect(InetSocketAddress(ip, port), 2500)
                return s
            } catch (_: Exception) {}
        }
        return null
    }

    @SuppressLint("MissingPermission")
    @Suppress("DEPRECATION")
    private suspend fun connect(ctx: Context, q: JSONObject): Socket? {
        val port = q.optInt("p", PORT)
        val ips = mutableListOf<String>()
        q.optJSONArray("i")?.let { a -> for (i in 0 until a.length()) ips += a.getString(i) }
        // 1) the same Wi-Fi: the receiver's address answers directly
        tryConnect(ips, port, null)?.let { return it }
        val ssid = q.optString("s"); val pass = q.optString("k")
        if (ssid.isEmpty()) return null
        val cm = ctx.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        // 2) join the receiver's hotspot
        if (Build.VERSION.SDK_INT >= 29) {
            message.value = "در حال وصل شدن به هات‌اسپاتِ ${peer.value}… (اگر گوشی پرسید، «اتصال» را بزن)"
            val spec = WifiNetworkSpecifier.Builder().setSsid(ssid).apply { if (pass.isNotEmpty()) setWpa2Passphrase(pass) }.build()
            val req = NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).setNetworkSpecifier(spec).build()
            val net = withTimeoutOrNull(60_000L) {
                suspendCancellableCoroutine<Network?> { cont ->
                    val cb = object : ConnectivityManager.NetworkCallback() {
                        override fun onAvailable(network: Network) { if (cont.isActive) cont.resume(network) }
                        override fun onUnavailable() { if (cont.isActive) cont.resume(null) }
                    }
                    netCb = cb
                    try { cm.requestNetwork(req, cb) } catch (e: Exception) { if (cont.isActive) cont.resume(null) }
                }
            } ?: return null
            val gw = try {
                val lp = cm.getLinkProperties(net)
                val fromRoutes = lp?.routes?.mapNotNull { r -> r.gateway?.hostAddress?.takeIf { it != "0.0.0.0" && !it.contains(':') } } ?: emptyList()
                val dhcp = if (Build.VERSION.SDK_INT >= 30) listOfNotNull(lp?.dhcpServerAddress?.hostAddress) else emptyList()
                (dhcp + fromRoutes).distinct()
            } catch (e: Exception) { emptyList() }
            repeat(6) {
                tryConnect(gw + ips, port, net)?.let { return it }
                delay(1000)
            }
            return null
        } else {
            message.value = "در حال وصل شدن به هات‌اسپاتِ ${peer.value}…"
            val wifi = ctx.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            val conf = WifiConfiguration().apply { SSID = "\"$ssid\""; preSharedKey = "\"$pass\"" }
            val nid = wifi.addNetwork(conf)
            if (nid >= 0) { wifi.disconnect(); wifi.enableNetwork(nid, true); wifi.reconnect() }
            repeat(20) {
                delay(1000)
                val gwInt = wifi.dhcpInfo?.gateway ?: 0
                val gw = if (gwInt != 0) "${gwInt and 0xff}.${gwInt shr 8 and 0xff}.${gwInt shr 16 and 0xff}.${gwInt shr 24 and 0xff}" else null
                tryConnect(listOfNotNull(gw) + ips, port, null)?.let { return it }
            }
            return null
        }
    }

    private fun open(ctx: Context, p: Part): InputStream =
        if (p.src.startsWith("/")) File(p.src).inputStream() else ctx.contentResolver.openInputStream(Uri.parse(p.src)) ?: throw IllegalStateException("unreadable")

    private fun stream(ctx: Context, s: Socket, tok: String, items: List<Item>) {
        s.soTimeout = 60_000
        s.sendBufferSize = 1 shl 20
        val out = DataOutputStream(s.getOutputStream().buffered(256 * 1024))
        val inp = DataInputStream(s.getInputStream())
        val h = JSONObject().put("t", tok).put("n", device()).put("items", JSONArray(items.map { it2 ->
            JSONObject().put("id", it2.id).put("kind", it2.kind).put("label", it2.label).put("pkg", it2.pkg).put("ver", it2.ver)
                .put("parts", JSONArray(it2.parts.map { p -> JSONObject().put("name", p.name).put("size", p.size).put("mime", p.mime) }))
        }))
        val hb = h.toString().toByteArray()
        out.write(MAGIC.toByteArray()); out.writeInt(hb.size); out.write(hb); out.flush()
        if (inp.readByte().toInt() != 1) throw IllegalStateException("the code is old — scan the new one")
        phase.value = "sending"; message.value = "در حال ارسال به ${peer.value}"
        var bytes = 0L; var t0 = System.currentTimeMillis()
        for (it2 in items) {
            upd(it2.id) { x -> x.copy(state = "go") }
            var done = 0L
            for (p in it2.parts) {
                var left = p.size
                open(ctx, p).use { input ->
                    val buf = ByteArray(256 * 1024)
                    while (left > 0) {
                        val n = input.read(buf, 0, minOf(buf.size.toLong(), left).toInt())
                        if (n < 0) throw IllegalStateException("${p.name} got shorter")
                        out.write(buf, 0, n); left -= n; done += n; bytes += n
                        if (tick(it2.id, done, bytes, t0)) { bytes = 0; t0 = System.currentTimeMillis() }
                    }
                }
            }
            out.flush()
            if (inp.readByte().toInt() != 1) throw IllegalStateException("the receiver could not save ${it2.label}")
            upd(it2.id) { x -> x.copy(done = x.size, state = "done") }
        }
    }

    // ------------------------------------------------------------ cleanup
    private fun releaseNetwork(ctx: Context) {
        netCb?.let { cb -> try { (ctx.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager).unregisterNetworkCallback(cb) } catch (_: Exception) {} }
        netCb = null
    }

    fun stop(ctx: Context) {
        job?.cancel(); job = null
        try { server?.close() } catch (_: Exception) {}
        server = null
        try { hotspot?.close() } catch (_: Exception) {}
        hotspot = null
        releaseNetwork(ctx)
        qr.value = null
        if (phase.value != "done" && phase.value != "failed") phase.value = "idle"
    }

    fun reset(ctx: Context) {
        stop(ctx)
        phase.value = "idle"; message.value = ""; xfers.value = emptyList(); peer.value = ""
    }

    /** Permissions the hotspot / joining needs on this Android version. */
    fun neededPermissions(): Array<String> = when {
        Build.VERSION.SDK_INT >= 33 -> arrayOf(android.Manifest.permission.NEARBY_WIFI_DEVICES)
        else -> arrayOf(android.Manifest.permission.ACCESS_FINE_LOCATION)
    }
    fun hasPermissions(ctx: Context) = neededPermissions().all { ContextCompat.checkSelfPermission(ctx, it) == PackageManager.PERMISSION_GRANTED }

    fun mediaPermissions(video: Boolean): Array<String> = when {
        Build.VERSION.SDK_INT >= 34 -> arrayOf(if (video) android.Manifest.permission.READ_MEDIA_VIDEO else android.Manifest.permission.READ_MEDIA_IMAGES, android.Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED)
        Build.VERSION.SDK_INT >= 33 -> arrayOf(if (video) android.Manifest.permission.READ_MEDIA_VIDEO else android.Manifest.permission.READ_MEDIA_IMAGES)
        else -> arrayOf(android.Manifest.permission.READ_EXTERNAL_STORAGE)
    }
    fun hasMedia(ctx: Context, video: Boolean): Boolean {
        val p = mediaPermissions(video)
        return if (Build.VERSION.SDK_INT >= 34) p.any { ContextCompat.checkSelfPermission(ctx, it) == PackageManager.PERMISSION_GRANTED }
        else p.all { ContextCompat.checkSelfPermission(ctx, it) == PackageManager.PERMISSION_GRANTED }
    }
}
