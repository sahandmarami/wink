package app.wink.phone

import okhttp3.MediaType.Companion.toMediaType
import okhttp3.MultipartBody
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okio.BufferedSink
import org.json.JSONObject
import java.io.IOException
import java.util.concurrent.TimeUnit

/** The few Bale Bot API calls Wink Phone needs (https://tapi.bale.ai, Telegram-shaped). */
class Bale(private val token: String, private val chat: Long) {
    private val base = "https://tapi.bale.ai/bot$token/"
    private val http = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(120, TimeUnit.SECONDS)
        .writeTimeout(300, TimeUnit.SECONDS)
        .retryOnConnectionFailure(true)
        .build()
    private val jsonType = "application/json".toMediaType()

    fun call(method: String, body: JSONObject = JSONObject()): JSONObject {
        val req = Request.Builder().url(base + method).post(body.toString().toRequestBody(jsonType)).build()
        http.newCall(req).execute().use { r ->
            val text = r.body?.string() ?: throw IOException("empty answer")
            val o = JSONObject(text)
            if (!o.optBoolean("ok")) throw IOException(o.optString("description", "refused (${r.code})"))
            return o
        }
    }

    private fun <T> retry(times: Int = 3, f: () -> T): T {
        var last: Exception? = null
        repeat(times) { n ->
            try {
                return f()
            } catch (e: Exception) {
                last = e
                Thread.sleep(700L * (n + 1))
            }
        }
        throw last ?: IOException("failed")
    }

    /** Uploads one blob as a document into the chat → (message_id, file_id). */
    fun sendDocument(bytes: ByteArray, name: String, progress: (Long) -> Unit = {}): Pair<Long, String> = retry {
        val doc = object : RequestBody() {
            override fun contentType() = "application/octet-stream".toMediaType()
            override fun contentLength() = bytes.size.toLong()
            override fun writeTo(sink: BufferedSink) {
                var off = 0
                while (off < bytes.size) {
                    val n = minOf(64 * 1024, bytes.size - off)
                    sink.write(bytes, off, n)
                    off += n
                    progress(off.toLong())
                }
            }
        }
        val body = MultipartBody.Builder().setType(MultipartBody.FORM)
            .addFormDataPart("chat_id", chat.toString())
            .addFormDataPart("disable_notification", "true")
            .addFormDataPart("document", name, doc)
            .build()
        val req = Request.Builder().url(base + "sendDocument").post(body).build()
        http.newCall(req).execute().use { r ->
            val o = JSONObject(r.body?.string() ?: throw IOException("empty answer"))
            if (!o.optBoolean("ok")) throw IOException(o.optString("description", "upload refused"))
            val res = o.getJSONObject("result")
            val fid = res.optJSONObject("document")?.optString("file_id").orEmpty()
            if (fid.isEmpty()) throw IOException("no file_id")
            res.getLong("message_id") to fid
        }
    }

    fun download(fileId: String): ByteArray = retry {
        val f = call("getFile", JSONObject().put("file_id", fileId)).getJSONObject("result")
        val path = f.optString("file_path", fileId)
        val url = if (path.startsWith("http")) path else "https://tapi.bale.ai/file/bot$token/$path"
        http.newCall(Request.Builder().url(url).get().build()).execute().use { r ->
            if (!r.isSuccessful) throw IOException("download ${r.code}")
            r.body?.bytes() ?: throw IOException("empty file")
        }
    }

    fun shortDescription(): String = call("getMyShortDescription").getJSONObject("result").optString("short_description")
    fun setDescription(text: String) = retry { call("setMyDescription", JSONObject().put("description", text)) }
    fun delete(mid: Long) = try { call("deleteMessage", JSONObject().put("chat_id", chat).put("message_id", mid)) } catch (_: Exception) { null }
}
