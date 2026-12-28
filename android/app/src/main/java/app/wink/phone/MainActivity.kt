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
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions

class MainActivity : ComponentActivity() {
    private var camUri: Uri? = null

    private val scan = registerForActivityResult(ScanContract()) { r ->
        val text = r.contents ?: return@registerForActivityResult
        if (Engine.pair(text)) toast("جفت شد ✓ — حالا هر چیزی بفرست")
        else toast("این کد مال وینک نیست — کد داخل پنل گوشیِ وینک را اسکن کن")
    }
    private val pickMedia = registerForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(50)) { uris ->
        Engine.sendUris(uris, false)
    }
    private val pickFiles = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        uris.forEach { u -> try { contentResolver.takePersistableUriPermission(u, Intent.FLAG_GRANT_READ_URI_PERMISSION) } catch (_: Exception) {} }
        Engine.sendUris(uris, false)
    }
    private val takePhoto = registerForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        if (ok) camUri?.let { Engine.sendUris(listOf(it), false) }
    }
    private val takeVideo = registerForActivityResult(ActivityResultContracts.CaptureVideo()) { ok ->
        if (ok) camUri?.let { Engine.sendUris(listOf(it), false) }
    }
    private val askPerm = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { }

    private fun toast(s: String) = Toast.makeText(this, s, Toast.LENGTH_LONG).show()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val actions = Actions(
            scan = {
                scan.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setPrompt("کد QR پنل گوشیِ وینک را اسکن کن")
                    .setBeepEnabled(false).setOrientationLocked(false))
            },
            gallery = { pickMedia.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)) },
            files = { pickFiles.launch(arrayOf("*/*")) },
            photo = { camUri = Files.cameraUri(this, false); takePhoto.launch(camUri!!) },
            video = { camUri = Files.cameraUri(this, true); takeVideo.launch(camUri!!) },
        )
        setContent { WinkTheme { App(actions) } }
        val want = mutableListOf<String>()
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) want += Manifest.permission.POST_NOTIFICATIONS
        if (Build.VERSION.SDK_INT < 29 && ContextCompat.checkSelfPermission(this, Manifest.permission.WRITE_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED) want += Manifest.permission.WRITE_EXTERNAL_STORAGE
        if (want.isNotEmpty()) askPerm.launch(want.toTypedArray())
        if (savedInstanceState == null) handleShare(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleShare(intent)
    }

    override fun onStart() {
        super.onStart()
        Engine.visible = true
        if (Engine.prefs.pairing != null && Engine.prefs.keepAlive) Engine.startService()
    }

    override fun onStop() {
        Engine.visible = false
        super.onStop()
    }

    /** "Share → Wink" from any app: text, one file, or many. */
    private fun handleShare(i: Intent?) {
        if (i == null || (i.action != Intent.ACTION_SEND && i.action != Intent.ACTION_SEND_MULTIPLE)) return
        if (Engine.prefs.pairing == null) { toast("اول گوشی را با وینک جفت کن"); return }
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
