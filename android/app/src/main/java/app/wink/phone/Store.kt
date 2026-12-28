package app.wink.phone

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** One chat line. kind: text | file | hello. st: sending | sent | delivered | failed | receiving | done */
data class Msg(
    val id: String,
    val mine: Boolean,
    val kind: String,
    val text: String = "",
    val name: String = "",
    val size: Long = 0,
    val mime: String = "",
    val uri: String = "",
    val at: Long = System.currentTimeMillis(),
    val st: String = "",
    val via: String = "",
    val p: Int = 0,
    val why: String = "",
) {
    fun json(): JSONObject = JSONObject().apply {
        put("id", id); put("mine", mine); put("kind", kind); put("text", text); put("name", name); put("size", size)
        put("mime", mime); put("uri", uri); put("at", at); put("st", st); put("via", via); put("p", p); put("why", why)
    }

    val isImage get() = mime.startsWith("image/")
    val isVideo get() = mime.startsWith("video/")

    companion object {
        fun from(o: JSONObject) = Msg(
            o.optString("id"), o.optBoolean("mine"), o.optString("kind"), o.optString("text"), o.optString("name"),
            o.optLong("size"), o.optString("mime"), o.optString("uri"), o.optLong("at"), o.optString("st"),
            o.optString("via"), o.optInt("p"), o.optString("why"),
        )
    }
}

class Store(ctx: Context) {
    private val file = File(ctx.filesDir, "chat.json")
    private val _msgs = MutableStateFlow(load())
    val msgs: StateFlow<List<Msg>> = _msgs
    private var lastSave = 0L

    private fun load(): List<Msg> = try {
        val a = JSONArray(file.readText())
        (0 until a.length()).map { Msg.from(a.getJSONObject(it)) }.map {
            // anything still moving when the app died did not finish
            if (it.st == "sending" || it.st == "receiving") it.copy(st = "failed", why = "interrupted") else it
        }
    } catch (e: Exception) {
        emptyList()
    }

    @Synchronized
    private fun save(force: Boolean) {
        val now = System.currentTimeMillis()
        if (!force && now - lastSave < 1500) return
        lastSave = now
        try {
            val a = JSONArray()
            _msgs.value.takeLast(600).forEach { a.put(it.json()) }
            val tmp = File(file.parentFile, "chat.json.tmp")
            tmp.writeText(a.toString())
            tmp.renameTo(file)
        } catch (_: Exception) {
        }
    }

    @Synchronized
    fun add(m: Msg) {
        _msgs.value = _msgs.value + m
        save(true)
    }

    @Synchronized
    fun update(id: String, done: Boolean = true, f: (Msg) -> Msg) {
        val list = _msgs.value
        val i = list.indexOfLast { it.id == id }
        if (i < 0) return
        _msgs.value = list.toMutableList().also { it[i] = f(it[i]) }
        save(done)
    }

    fun get(id: String): Msg? = _msgs.value.lastOrNull { it.id == id }

    @Synchronized
    fun remove(id: String) {
        _msgs.value = _msgs.value.filter { it.id != id }
        save(true)
    }

    @Synchronized
    fun clear() {
        _msgs.value = emptyList()
        save(true)
    }
}
