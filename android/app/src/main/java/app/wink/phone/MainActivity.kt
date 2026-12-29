package app.wink.phone

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import androidx.core.content.IntentCompat
import androidx.lifecycle.lifecycleScope
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private var camUri: Uri? = null
    private var permDone: ((Boolean) -> Unit)? = null

    private val scan = registerForActivityResult(ScanContract()) { r ->
        val text = r.contents ?: return@registerForActivityResult
        if (Engine.pair(text)) toast("جفت شد ✓ — حالا هر چیزی بفرست")
        else if (text.trim().startsWith("{\"x\"")) toast("این کدِ اشتراک بین دو گوشی است — از بخش «اشتراک ← ارسال» اسکنش کن")
        else toast("این کد مال وینک نیست — کد داخل پنل گوشیِ وینک را اسکن کن")
    }
    private val scanShare = registerForActivityResult(ScanContract()) { r ->
        val text = r.contents ?: return@registerForActivityResult
        Share.send(applicationContext, text)
    }
    private val pickMedia = registerForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(50)) { uris ->
        Engine.sendUris(uris, false)
    }
    private val pickFiles = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        uris.forEach { u -> try { contentResolver.takePersistableUriPermission(u, Intent.FLAG_GRANT_READ_URI_PERMISSION) } catch (_: Exception) {} }
        Engine.sendUris(uris, false)
    }
    private val pickShareFiles = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        uris.forEach { u ->
            try { contentResolver.takePersistableUriPermission(u, Intent.FLAG_GRANT_READ_URI_PERMISSION) } catch (_: Exception) {}
            val item = Share.fileItem(this, u)
            if (!Share.isSelected(item.id)) Share.toggle(item)
        }
    }
    private val takePhoto = registerForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        if (ok) camUri?.let { Engine.sendUris(listOf(it), false) }
    }
    private val takeVideo = registerForActivityResult(ActivityResultContracts.CaptureVideo()) { ok ->
        if (ok) camUri?.let { Engine.sendUris(listOf(it), false) }
    }
    private val askPerm = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { res ->
        val cb = permDone; permDone = null
        Health.refresh(this)
        cb?.invoke(res.isNotEmpty() && res.values.all { it })
    }

    private fun toast(s: String) = Toast.makeText(this, s, Toast.LENGTH_LONG).show()

    private fun scanOptions(prompt: String) = ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setPrompt(prompt).setBeepEnabled(false).setOrientationLocked(false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Look.load()
        val actions = Actions(
            scan = { scan.launch(scanOptions("کد QR پنل گوشیِ وینک را اسکن کن")) },
            gallery = { pickMedia.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)) },
            files = { pickFiles.launch(arrayOf("*/*")) },
            photo = { camUri = Files.cameraUri(this, false); takePhoto.launch(camUri!!) },
            video = { camUri = Files.cameraUri(this, true); takeVideo.launch(camUri!!) },
            scanShare = { scanShare.launch(scanOptions("کدی را که گوشیِ گیرنده نشان می‌دهد اسکن کن")) },
            pickShareFiles = { pickShareFiles.launch(arrayOf("*/*")) },
            askPerms = { perms, done ->
                val missing = perms.filter { ContextCompat.checkSelfPermission(this, it) != PackageManager.PERMISSION_GRANTED }
                if (missing.isEmpty()) done(true) else { permDone = done; askPerm.launch(missing.toTypedArray()) }
            },
        )
        setContent { WinkTheme { App(actions) } }
        val want = mutableListOf<String>()
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) want += Manifest.permission.POST_NOTIFICATIONS
        if (Build.VERSION.SDK_INT < 29 && ContextCompat.checkSelfPermission(this, Manifest.permission.WRITE_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED) want += Manifest.permission.WRITE_EXTERNAL_STORAGE
        if (want.isNotEmpty()) askPerm.launch(want.toTypedArray())
        if (savedInstanceState == null) { handleShare(intent); handleOpen(intent) }
        CheckWorker.schedule(this)
        // a quiet look for a new version (at most every 12 hours); the chat shows a banner when there is one
        if (Engine.prefs.autoUpdate && System.currentTimeMillis() - Engine.prefs.lastUpdateCheck > 12 * 3600_000L) {
            lifecycleScope.launch { try { Updater.check(this@MainActivity, quiet = true) } catch (_: Exception) {} }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleShare(intent)
        handleOpen(intent)
    }

    /** A tap on a message notification: show the chat, whatever tab was open. */
    private fun handleOpen(i: Intent?) {
        if (i?.getBooleanExtra(Notifier.EXTRA_CHAT, false) == true) {
            Health.openChat.value = Health.openChat.value + 1
            i.removeExtra(Notifier.EXTRA_CHAT)
        }
    }

    override fun onResume() {
        super.onResume()
        // back from system settings (notifications, battery): show the new state
        Health.refresh(this)
    }

    override fun onStart() {
        super.onStart()
        Engine.visible = true
        Notifier.clear(this)
        if (Engine.prefs.pairing != null && Engine.prefs.keepAlive) Engine.startService()
    }

    override fun onStop() {
        Engine.visible = false
        super.onStop()
    }

    /** "Share → Wink" from any app: text, one file, or many. */
    private fun handleShare(i: Intent?) {
        if (i == null || (i.action != Intent.ACTION_SEND && i.action != Intent.ACTION_SEND_MULTIPLE)) return
        if (Engine.prefs.pairing == null) { toast("اول گوشی را با وینکِ کامپیوتر جفت کن"); return }
        val uris = mutableListOf<Uri>()
        if (i.action == Intent.ACTION_SEND) {
            IntentCompat.getParcelableExtra(i, Intent.EXTRA_STREAM, Uri::class.java)?.let { uris += it }
        } else {
            IntentCompat.getParcelableArrayListExtra(i, Intent.EXTRA_STREAM, Uri::class.java)?.let { uris += it }
        }
        if (uris.isNotEmpty()) {
            Engine.sendUris(uris, true)
            toast(if (uris.size == 1) "در حال ارسال به کامپیوتر…" else "در حال ارسال ${uris.size} فایل به کامپیوتر…")
        } else {
            val t = i.getStringExtra(Intent.EXTRA_TEXT) ?: i.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
            if (!t.isNullOrBlank()) { Engine.sendText(t); toast("فرستاده شد") }
        }
        // consume it, so a rotation does not send it twice
        i.action = Intent.ACTION_MAIN
        setIntent(i)
    }
}
