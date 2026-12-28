package app.wink.phone

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import java.io.File
import java.io.OutputStream

object Files {
    data class Info(val name: String, val size: Long, val mime: String)

    fun info(ctx: Context, uri: Uri): Info {
        var name = "file"
        var size = -1L
        try {
            ctx.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    c.getString(0)?.let { name = it }
                    if (!c.isNull(1)) size = c.getLong(1)
                }
            }
        } catch (_: Exception) {
        }
        if (uri.scheme == "file") uri.path?.let { val f = File(it); name = f.name; size = f.length() }
        val mime = ctx.contentResolver.getType(uri) ?: mimeOf(name)
        if (!name.contains('.')) MimeTypeMap.getSingleton().getExtensionFromMimeType(mime)?.let { name = "$name.$it" }
        return Info(name, size, mime)
    }

    fun mimeOf(name: String): String =
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

    fun clean(name: String): String {
        val n = name.filter { !it.isISOControl() && it !in "\"\\/:*?<>|" }.trim().trim('.').take(120)
        return n.ifEmpty { "file_${System.currentTimeMillis()}" }
    }

    /** A new file in Downloads/Wink. Returns its uri and a stream; call [finish] after writing. */
    fun create(ctx: Context, name: String, mime: String): Pair<Uri, OutputStream> {
        val safe = clean(name)
        if (Build.VERSION.SDK_INT >= 29) {
            val cv = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, safe)
                put(MediaStore.MediaColumns.MIME_TYPE, mime)
                put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/Wink")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val uri = ctx.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, cv)
                ?: throw IllegalStateException("cannot create the file")
            return uri to (ctx.contentResolver.openOutputStream(uri) ?: throw IllegalStateException("cannot write"))
        }
        @Suppress("DEPRECATION")
        val dir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Wink").apply { mkdirs() }
        var f = File(dir, safe)
        var n = 2
        while (f.exists()) {
            f = File(dir, safe.substringBeforeLast('.') + " ($n)" + (if (safe.contains('.')) "." + safe.substringAfterLast('.') else ""))
            n++
        }
        return Uri.fromFile(f) to f.outputStream()
    }

    fun finish(ctx: Context, uri: Uri) {
        if (Build.VERSION.SDK_INT >= 29 && uri.scheme == "content") {
            try { ctx.contentResolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null) } catch (_: Exception) {}
        }
    }

    fun discard(ctx: Context, uri: Uri) {
        try {
            if (uri.scheme == "file") File(uri.path!!).delete() else ctx.contentResolver.delete(uri, null, null)
        } catch (_: Exception) {
        }
    }

    /** A uri other apps may read (file:// is wrapped in our FileProvider). */
    fun shareable(ctx: Context, uri: Uri): Uri =
        if (uri.scheme == "file") FileProvider.getUriForFile(ctx, ctx.packageName + ".files", File(uri.path!!)) else uri

    fun open(ctx: Context, m: Msg) {
        if (m.uri.isEmpty()) return
        val u = shareable(ctx, Uri.parse(m.uri))
        val i = Intent(Intent.ACTION_VIEW).setDataAndType(u, m.mime.ifEmpty { "*/*" })
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        try { ctx.startActivity(Intent.createChooser(i, m.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: Exception) {}
    }

    fun share(ctx: Context, m: Msg) {
        val i = Intent(Intent.ACTION_SEND).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        if (m.kind == "text") {
            i.type = "text/plain"; i.putExtra(Intent.EXTRA_TEXT, m.text)
        } else {
            if (m.uri.isEmpty()) return
            i.type = m.mime.ifEmpty { "*/*" }; i.putExtra(Intent.EXTRA_STREAM, shareable(ctx, Uri.parse(m.uri)))
        }
        try { ctx.startActivity(Intent.createChooser(i, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: Exception) {}
    }

    /** Copies a shared item into app storage: a share's read permission ends with the sharing app's task. */
    fun keepCopy(ctx: Context, uri: Uri, name: String): Uri? = try {
        val dir = File(ctx.filesDir, "outbox").apply { mkdirs() }
        val f = File(dir, System.currentTimeMillis().toString() + "_" + clean(name))
        ctx.contentResolver.openInputStream(uri)?.use { input -> f.outputStream().use { input.copyTo(it, 256 * 1024) } }
        Uri.fromFile(f)
    } catch (e: Exception) {
        null
    }

    fun cameraUri(ctx: Context, video: Boolean): Uri {
        val dir = File(ctx.cacheDir, "camera").apply { mkdirs() }
        val f = File(dir, (if (video) "VID_" else "IMG_") + System.currentTimeMillis() + if (video) ".mp4" else ".jpg")
        return FileProvider.getUriForFile(ctx, ctx.packageName + ".files", f)
    }
}
