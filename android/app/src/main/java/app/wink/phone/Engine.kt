package app.wink.phone

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

/**
 * Moves everything between the phone and Wink on the PC.
 *  - LAN first: Wink's HTTP server on the same network, streamed, no size limit.
 *  - Bale otherwise: AES-256-GCM chunks (≤18 MB) uploaded as documents to the user's chat with their
 *    own bot, an encrypted manifest chained to the previous one, and an encrypted pointer in the bot's
 *    description. Wink answers the same way through the bot's short description. Chunk messages are
 *    deleted again once the other side acknowledged them.
 */
object Engine {
    private const val CHUNK = 18 * 1024 * 1024
    private const val PAR = 3

    lateinit var app: Context
    lateinit var prefs: Prefs
    lateinit var store: Store

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val queue = Channel<Out>(Channel.UNLIMITED)
    private val chain = Mutex()
    private val pub = Mutex()
    private val seen = LinkedHashSet<String>()

    /** "lan" | "bale" | "connecting" | "offline" */
    val road = MutableStateFlow("connecting")
    val paired = MutableStateFlow(false)
    val pcName = MutableStateFlow("")
    val busy = MutableStateFlow(0)

    @Volatile var visible = false
    @Volatile var serviceOn = false
    @Volatile var working = false   // a background check (CheckWorker) is running
    @Volatile private var lanBase: String? = null
    @Volatile private var lanMissAt = 0L
    private val step = Mutex()
    private var lastSeenPtr = ""
    private var ptrRetries = 0
    private val active get() = visible || serviceOn || working

    data class Out(val id: String, val kind: String, val text: String = "", val uri: Uri? = null,
                   val name: String = "", val size: Long = 0, val mime: String = "")

    fun init(ctx: Context) {
        app = ctx.applicationContext
        prefs = Prefs(app)
        store = Store(app)
        seen.addAll(prefs.seen)
        prefs.pairing?.let { paired.value = true; pcName.value = it.pcName }
        scope.launch { for (o in queue) send(o) }
        scope.launch { lanLoop() }
        scope.launch { baleLoop() }
    }

    // ------------------------------------------------------------ pairing
    fun pair(qr: String): Boolean {
        val p = Pairing.parse(qr) ?: return false
        prefs.resetForPairing(p)
        lanBase = null
        paired.value = true
        pcName.value = p.pcName
        road.value = "connecting"
        val device = (Build.MANUFACTURER.replaceFirstChar { it.uppercase() } + " " + Build.MODEL).trim()
        scope.launch {
            try { publish(Bale(p.token, p.chat), p) } catch (_: Exception) {}
        }
        queue.trySend(Out(Crypto.randomHex(8), "hello", text = device))
        startService()
        return true
    }

    fun unpair() {
        prefs.pairing = null
        paired.value = false
        lanBase = null
        road.value = "offline"
    }

    // ------------------------------------------------------------ the outbox
    fun sendText(text: String) {
        val t = text.trim()
        if (t.isEmpty()) return
        val id = Crypto.randomHex(8)
        store.add(Msg(id, true, "text", text = t, st = "sending"))
        queue.trySend(Out(id, "text", text = t))
        startService()
    }

    /** `copy`: the uri comes from another app's share and must be read now, while we may. */
    fun sendUris(uris: List<Uri>, copy: Boolean) {
        if (uris.isEmpty()) return
        scope.launch {
            for (u in uris) {
                var info = Files.info(app, u)
                var uri = u
                if (copy || info.size < 0) {
                    val kept = Files.keepCopy(app, u, info.name) ?: continue
                    uri = kept
                    info = info.copy(size = File(kept.path!!).length())
                }
                val id = Crypto.randomHex(8)
                store.add(Msg(id, true, "file", name = info.name, size = info.size, mime = info.mime, uri = uri.toString(), st = "sending"))
                queue.trySend(Out(id, "file", uri = uri, name = info.name, size = info.size, mime = info.mime))
            }
        }
        startService()
    }

    fun retry(id: String) {
        val m = store.get(id) ?: return
        if (!m.mine || m.st != "failed") return
        store.update(id) { it.copy(st = "sending", p = 0, why = "") }
        if (m.kind == "text") queue.trySend(Out(id, "text", text = m.text))
        else queue.trySend(Out(id, "file", uri = Uri.parse(m.uri), name = m.name, size = m.size, mime = m.mime))
        startService()
    }

    private suspend fun send(o: Out) {
        val p = prefs.pairing ?: run { fail(o.id, "not paired"); return }
        busy.value = busy.value + 1
        try {
            if (o.kind != "hello" && store.get(o.id) == null) return // deleted while waiting
            // 1) the direct road
            val lan = Lan(app, p)
            // a fresh search only when the background loop has not just failed one (no waiting on mobile data)
            val base = lanBase ?: if (System.currentTimeMillis() - lanMissAt > 20_000) lan.find(prefs.lastIp)?.also { setLan(it) } else null
            if (base == null) lanMissAt = System.currentTimeMillis()
            if (base != null) {
                try {
                    val ok = if (o.kind == "file") {
                        var last = 0L
                        lan.sendItem(base, o.id, "file", o.name, o.mime, o.size, System.currentTimeMillis(),
                            { app.contentResolver.openInputStream(o.uri!!) ?: throw IllegalStateException("unreadable") }) { sent ->
                            val now = System.currentTimeMillis()
                            if (now - last > 300) { last = now; store.update(o.id, false) { it.copy(p = pct(sent, o.size), via = "lan") } }
                        }
                    } else lan.sendText(base, o.id, o.kind, o.text, System.currentTimeMillis())
                    if (ok) {
                        store.update(o.id) { it.copy(st = "delivered", via = "lan", p = 100) }
                        return
                    }
                } catch (e: Exception) {
                    lanBase = null
                    if (road.value == "lan") road.value = "bale"
                }
            }
            // 2) Bale
            store.update(o.id, false) { it.copy(via = "bale", p = 0) }
            try {
                sendBale(o, p)
                store.update(o.id) { it.copy(st = "sent", p = 100) }
            } catch (e: Exception) {
                fail(o.id, e.message ?: "failed")
            }
        } finally {
            busy.value = busy.value - 1
        }
    }

    private fun fail(id: String, why: String) = store.update(id) { it.copy(st = "failed", why = why) }
    private fun pct(done: Long, total: Long) = if (total > 0) ((done * 100) / total).toInt().coerceIn(0, 100) else 0

    private fun readUpTo(input: InputStream, max: Int): ByteArray {
        val buf = ByteArray(max)
        var off = 0
        while (off < max) {
            val r = input.read(buf, off, max - off)
            if (r < 0) break
            off += r
        }
        return if (off == max) buf else buf.copyOf(off)
    }

    private suspend fun sendBale(o: Out, p: Pairing) {
        val bale = Bale(p.token, p.chat)
        val mids = mutableListOf<Long>()
        val m = JSONObject().put("v", 1).put("id", o.id).put("at", System.currentTimeMillis())
        if (o.kind == "file") {
            val md = MessageDigest.getInstance("SHA-256")
            val got = ConcurrentHashMap<Int, Pair<Long, String>>()
            val sent = AtomicLong(0)
            val sem = Semaphore(PAR)
            var total = 0L
            var count = 0
            try {
                coroutineScope {
                    val input = app.contentResolver.openInputStream(o.uri!!) ?: throw IllegalStateException("unreadable")
                    input.use {
                        while (true) {
                            sem.acquire()
                            val buf = readUpTo(input, CHUNK)
                            if (buf.isEmpty() && count > 0) { sem.release(); break }
                            md.update(buf)
                            total += buf.size
                            val i = count++
                            launch(Dispatchers.IO) {
                                try {
                                    val enc = Crypto.seal(p.key, Crypto.chunkAad(o.id, i), buf)
                                    var last = 0L
                                    var mine = 0L
                                    got[i] = bale.sendDocument(enc, Crypto.randomHex(8) + ".wnk") { b ->
                                        val add = (b * buf.size / enc.size) - mine
                                        mine += add
                                        val all = sent.addAndGet(add)
                                        val now = System.currentTimeMillis()
                                        if (now - last > 400) { last = now; store.update(o.id, false) { it.copy(p = pct(all, o.size).coerceAtMost(99)) } }
                                    }
                                } finally {
                                    sem.release()
                                }
                            }
                            if (buf.size < CHUNK) break
                        }
                    }
                }
            } catch (e: Exception) {
                got.values.forEach { mids += it.first }
                deleteLater(p, mids)
                throw e
            }
            for (i in 0 until count) mids += got.getValue(i).first
            m.put("k", "file").put("n", o.name).put("mm", o.mime).put("z", total).put("h", Crypto.hex(md.digest()))
            m.put("c", JSONArray((0 until count).map { got.getValue(it).second }))
        } else {
            m.put("k", o.kind).put("t", o.text)
        }
        chain.withLock {
            val seq = prefs.outSeq + 1
            m.put("s", seq).put("ps", seq - 1).put("p", prefs.outManifest)
            val (mmid, mfid) = try {
                bale.sendDocument(Crypto.seal(p.key, Crypto.AAD_MANIFEST, m.toString().toByteArray()), Crypto.randomHex(8) + ".wnk")
            } catch (e: Exception) {
                deleteLater(p, mids); throw e
            }
            mids += mmid
            prefs.outSeq = seq
            prefs.outManifest = mfid
            val pend = prefs.pending
            pend.put(JSONObject().put("s", seq).put("id", o.id).put("mids", JSONArray(mids)))
            while (pend.length() > 200) pend.remove(0)
            prefs.pending = pend
        }
        publish(bale, p)
    }

    private fun deleteLater(p: Pairing, mids: List<Long>) {
        if (mids.isEmpty()) return
        val copy = mids.toList()
        scope.launch { val b = Bale(p.token, p.chat); copy.forEach { b.delete(it) } }
    }

    /** Our pointer in the bot description: what we sent last and what we took from the PC. */
    private suspend fun publish(bale: Bale, p: Pairing) = pub.withLock {
        val o = JSONObject().put("e", prefs.epoch).put("s", prefs.outSeq).put("m", prefs.outManifest).put("a", prefs.inSeq)
        bale.setDescription("W1." + Crypto.b64(Crypto.seal(p.key, Crypto.AAD_UP, o.toString().toByteArray())))
    }

    // ------------------------------------------------------------ receiving
    private fun isSeen(id: String) = synchronized(seen) { id in seen }
    private fun markSeen(id: String) = synchronized(seen) {
        seen += id
        while (seen.size > 400) seen.remove(seen.first())
        prefs.seen = seen.toList()
    }

    private fun setLan(base: String) {
        lanBase = base
        prefs.lastIp = Uri.parse(base).host ?: ""
        road.value = "lan"
    }

    private suspend fun lanLoop() {
        while (true) {
            val p = prefs.pairing
            if (!active || p == null) { lanBase = null; delay(2500); continue }
            val lan = Lan(app, p)
            val base = lanBase ?: lan.find(prefs.lastIp)?.also { setLan(it) }
            if (base == null) {
                lanMissAt = System.currentTimeMillis()
                if (road.value == "lan" || road.value == "connecting") road.value = "bale"
                delay(if (visible) 6000 else 15000)
                continue
            }
            try {
                val items = lan.poll(base, prefs.lanAfter)
                for (it in items) {
                    takeLan(lan, base, it)
                    prefs.lanAfter = maxOf(prefs.lanAfter, it.optLong("seq"))
                }
            } catch (e: Exception) {
                lanBase = null
                road.value = "bale"
                delay(1500)
            }
        }
    }

    private fun takeLan(lan: Lan, base: String, it: JSONObject) {
        val id = it.optString("id")
        if (id.isEmpty()) return
        if (isSeen(id)) { lan.ack(base, id); return }
        val at = it.optLong("at", System.currentTimeMillis())
        when (it.optString("k")) {
            "text" -> {
                store.add(Msg(id, false, "text", text = it.optString("t"), at = at, st = "done", via = "lan"))
                markSeen(id); lan.ack(base, id); Notifier.incoming(app, it.optString("t"))
            }
            "file" -> {
                val name = it.optString("n", "file")
                val size = it.optLong("z")
                val mime = it.optString("mm").ifEmpty { Files.mimeOf(name) }
                val (uri, out) = Files.create(app, name, mime)
                store.add(Msg(id, false, "file", name = name, size = size, mime = mime, uri = uri.toString(), at = at, st = "receiving", via = "lan"))
                try {
                    var last = 0L
                    val got = out.use { o -> lan.download(base, id, o) { n ->
                        val now = System.currentTimeMillis()
                        if (now - last > 300) { last = now; store.update(id, false) { m -> m.copy(p = pct(n, size)) } }
                    } }
                    if (got != size) throw IllegalStateException("short")
                    Files.finish(app, uri)
                    markSeen(id)
                    store.update(id) { m -> m.copy(st = "done", p = 100) }
                    lan.ack(base, id)
                    Notifier.incoming(app, "📎 $name")
                } catch (e: Exception) {
                    Files.discard(app, uri)
                    store.remove(id) // the PC falls back to Bale with the same id
                    throw e
                }
            }
        }
    }

    private suspend fun baleLoop() {
        while (true) {
            // in the background with instant delivery on: the PC talks over the Wi-Fi while we long-poll it,
            // so Bale only needs a slow look then; without the Wi-Fi road, Bale is the only way in
            delay(if (visible) 1500 else if (serviceOn) (if (lanBase != null) 20_000 else 5000) else 8000)
            if (!active) continue
            baleStep(false)
        }
    }

    /** One look at the PC's pointer in the bot's short description (shared by the loop and the worker). */
    private suspend fun baleStep(force: Boolean) = step.withLock {
        val p = prefs.pairing ?: return@withLock
        val bale = Bale(p.token, p.chat)
        try {
            val d = bale.shortDescription()
            if (lanBase == null) road.value = "bale"
            if (d == lastSeenPtr) return@withLock
            val ptr = readPointer(p, d)
            val complete = if (ptr == null) true else onPointer(bale, p, ptr, force || ptrRetries >= 4)
            if (complete || ptrRetries >= 5) { lastSeenPtr = d; ptrRetries = 0 } else ptrRetries++
        } catch (e: Exception) {
            if (lanBase == null) road.value = "offline"
        }
    }

    /** The background check (WorkManager, every ~15 min): the Wi-Fi road if the PC is there, then Bale. */
    suspend fun checkOnce() {
        val p = prefs.pairing ?: return
        working = true
        try {
            try {
                val lan = Lan(app, p)
                val base = lan.find(prefs.lastIp)
                if (base != null) {
                    val items = lan.poll(base, prefs.lanAfter)
                    for (it in items) {
                        takeLan(lan, base, it)
                        prefs.lanAfter = maxOf(prefs.lanAfter, it.optLong("seq"))
                    }
                }
            } catch (_: Exception) {}
            baleStep(true)
            // let a download that started finish before the worker returns
            var waited = 0
            while (busy.value > 0 && waited < 480) { delay(1000); waited++ }
        } finally {
            working = false
        }
    }

    private fun readPointer(p: Pairing, text: String): JSONObject? {
        val raw = Crypto.unb64(text.trim().removePrefix("W1.").takeIf { text.trim().startsWith("W1.") } ?: return null) ?: return null
        return Crypto.open(p.key, Crypto.AAD_DOWN, raw)?.let { try { JSONObject(String(it)) } catch (e: Exception) { null } }
    }

    private suspend fun onPointer(bale: Bale, p: Pairing, ptr: JSONObject, force: Boolean): Boolean {
        val e = ptr.optString("e")
        if (e != prefs.inEpoch) { prefs.inEpoch = e; prefs.inSeq = 0 }
        // acks for what we sent: mark delivered and clean the chat
        val a = ptr.optLong("a")
        if (a > prefs.outAcked && a <= prefs.outSeq) {
            prefs.outAcked = a
            val pend = prefs.pending
            val keep = JSONArray()
            val gone = mutableListOf<Long>()
            for (i in 0 until pend.length()) {
                val x = pend.getJSONObject(i)
                if (x.optLong("s") <= a) {
                    val id = x.optString("id")
                    store.update(id) { m -> if (m.st == "sent" || m.st == "sending") m.copy(st = "delivered") else m }
                    val ms = x.optJSONArray("mids") ?: JSONArray()
                    for (j in 0 until ms.length()) gone += ms.getLong(j)
                } else keep.put(x)
            }
            prefs.pending = keep
            deleteLater(p, gone)
        }
        val top = ptr.optLong("s")
        val last = prefs.inSeq
        if (top <= last) return true
        val list = mutableListOf<JSONObject>()
        var fid = ptr.optString("m")
        var complete = true
        while (fid.isNotEmpty() && list.size < 200) {
            val m = try {
                Crypto.open(p.key, Crypto.AAD_MANIFEST, bale.download(fid))?.let { JSONObject(String(it)) }
            } catch (ex: Exception) { null }
            if (m == null) { complete = false; break }
            if (m.optLong("s") > last) list += m
            if (m.optLong("ps") <= last) break
            fid = m.optString("p")
        }
        if (!complete && !force) return false
        for (m in list.sortedBy { it.optLong("s") }) {
            try { takeBale(bale, p, m) } catch (_: Exception) {}
            prefs.inSeq = m.optLong("s")
        }
        try { publish(bale, p) } catch (_: Exception) {}
        return complete && prefs.inSeq >= top
    }

    private suspend fun takeBale(bale: Bale, p: Pairing, m: JSONObject) {
        val id = m.optString("id")
        if (id.isEmpty() || isSeen(id)) return
        val at = m.optLong("at", System.currentTimeMillis())
        if (m.optString("k") == "text") {
            store.add(Msg(id, false, "text", text = m.optString("t"), at = at, st = "done", via = "bale"))
            markSeen(id)
            Notifier.incoming(app, m.optString("t"))
            return
        }
        if (m.optString("k") != "file") { markSeen(id); return }
        val name = m.optString("n", "file")
        val size = m.optLong("z")
        val mime = m.optString("mm").ifEmpty { Files.mimeOf(name) }
        val chunks = m.optJSONArray("c") ?: JSONArray()
        val tmp = File(app.cacheDir, "in_$id").apply { mkdirs() }
        val (uri, out) = Files.create(app, name, mime)
        store.add(Msg(id, false, "file", name = name, size = size, mime = mime, uri = uri.toString(), at = at, st = "receiving", via = "bale"))
        busy.value = busy.value + 1
        try {
            val done = AtomicLong(0)
            val sem = Semaphore(PAR)
            coroutineScope {
                (0 until chunks.length()).map { i ->
                    async(Dispatchers.IO) {
                        sem.withPermit {
                            val plain = Crypto.open(p.key, Crypto.chunkAad(id, i), bale.download(chunks.getString(i)))
                                ?: throw IllegalStateException("a chunk did not decrypt")
                            File(tmp, "$i").writeBytes(plain)
                            val d = done.addAndGet(plain.size.toLong())
                            store.update(id, false) { x -> x.copy(p = pct(d, size).coerceAtMost(99)) }
                        }
                    }
                }.awaitAll()
            }
            val md = MessageDigest.getInstance("SHA-256")
            out.use { o ->
                for (i in 0 until chunks.length()) {
                    val b = File(tmp, "$i").readBytes()
                    md.update(b); o.write(b)
                }
            }
            if (Crypto.hex(md.digest()) != m.optString("h")) throw IllegalStateException("checksum mismatch")
            Files.finish(app, uri)
            markSeen(id)
            store.update(id) { x -> x.copy(st = "done", p = 100) }
            Notifier.incoming(app, "📎 $name")
        } catch (e: Exception) {
            try { out.close() } catch (_: Exception) {}
            Files.discard(app, uri)
            store.update(id) { x -> x.copy(st = "failed", why = e.message ?: "failed") }
            throw e
        } finally {
            tmp.deleteRecursively()
            busy.value = busy.value - 1
        }
    }

    // ------------------------------------------------------------ the foreground service
    fun startService() {
        if (serviceOn) return
        try {
            ContextCompat.startForegroundService(app, Intent(app, TransferService::class.java))
        } catch (_: Exception) {
            // not allowed from the background right now: the next visit to the app starts it
        }
    }

    fun delete(id: String) = store.remove(id)
}
