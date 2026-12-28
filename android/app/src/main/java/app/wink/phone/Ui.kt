package app.wink.phone

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.AttachFile
import androidx.compose.material.icons.filled.Computer
import androidx.compose.material.icons.filled.Done
import androidx.compose.material.icons.filled.DoneAll
import androidx.compose.material.icons.filled.ErrorOutline
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.PhotoCamera
import androidx.compose.material.icons.filled.PhotoLibrary
import androidx.compose.material.icons.filled.PlayCircle
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Schedule
import androidx.compose.material.icons.filled.Videocam
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.AsyncImage
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

val Bg = Color(0xFF0E1621)
val Bar = Color(0xFF17212B)
val Mine = Color(0xFF2B5278)
val Theirs = Color(0xFF182533)
val Accent = Color(0xFF5FB3FF)
val Dim = Color(0xFF8A9BAD)
val Good = Color(0xFF7EE787)
val Bad = Color(0xFFFF6B6B)

val Vazir = FontFamily(
    Font(R.font.vazirmatn_regular, FontWeight.Normal),
    Font(R.font.vazirmatn_medium, FontWeight.Medium),
    Font(R.font.vazirmatn_bold, FontWeight.Bold),
)

@Composable
fun WinkTheme(content: @Composable () -> Unit) {
    val base = Typography()
    fun TextStyle.v() = copy(fontFamily = Vazir)
    val type = Typography(
        displayLarge = base.displayLarge.v(), displayMedium = base.displayMedium.v(), displaySmall = base.displaySmall.v(),
        headlineLarge = base.headlineLarge.v(), headlineMedium = base.headlineMedium.v(), headlineSmall = base.headlineSmall.v(),
        titleLarge = base.titleLarge.v(), titleMedium = base.titleMedium.v(), titleSmall = base.titleSmall.v(),
        bodyLarge = base.bodyLarge.v(), bodyMedium = base.bodyMedium.v(), bodySmall = base.bodySmall.v(),
        labelLarge = base.labelLarge.v(), labelMedium = base.labelMedium.v(), labelSmall = base.labelSmall.v(),
    )
    MaterialTheme(
        colorScheme = darkColorScheme(primary = Accent, background = Bg, surface = Bar, onSurface = Color.White, onBackground = Color.White, surfaceVariant = Theirs),
        typography = type,
    ) {
        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Rtl) { content() }
    }
}

class Actions(
    val scan: () -> Unit,
    val gallery: () -> Unit,
    val files: () -> Unit,
    val photo: () -> Unit,
    val video: () -> Unit,
)

private val fa = Locale("fa")
private fun clock(at: Long) = SimpleDateFormat("HH:mm", fa).format(Date(at))
private fun dayKey(at: Long): Int { val c = Calendar.getInstance().apply { timeInMillis = at }; return c.get(Calendar.YEAR) * 1000 + c.get(Calendar.DAY_OF_YEAR) }
private fun dayLabel(at: Long): String = if (dayKey(at) == dayKey(System.currentTimeMillis())) "امروز" else SimpleDateFormat("d MMMM", fa).format(Date(at))
fun sizeText(n: Long): String = when {
    n < 0 -> ""
    n < 1024 -> "$n B"
    n < 1024 * 1024 -> "${n / 1024} KB"
    n < 1024L * 1024 * 1024 -> String.format(Locale.US, "%.1f MB", n / 1048576.0)
    else -> String.format(Locale.US, "%.2f GB", n / 1073741824.0)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun App(a: Actions) {
    val paired by Engine.paired.collectAsState()
    val road by Engine.road.collectAsState()
    val pc by Engine.pcName.collectAsState()
    val ctx = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    var keep by remember { mutableStateOf(Engine.prefs.keepAlive) }
    Scaffold(
        containerColor = Bg,
        topBar = {
            TopAppBar(
                colors = TopAppBarDefaults.topAppBarColors(containerColor = Bar, titleContentColor = Color.White),
                title = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(38.dp).clip(CircleShape).background(Mine), contentAlignment = Alignment.Center) {
                            Icon(Icons.Filled.Computer, null, tint = Color.White, modifier = Modifier.size(20.dp))
                        }
                        Spacer(Modifier.width(10.dp))
                        Column {
                            Text(if (paired) pc.ifEmpty { "کامپیوتر" } else "وینک‌فون", fontSize = 16.sp, fontWeight = FontWeight.Bold, maxLines = 1)
                            if (paired) {
                                val (txt, col) = when (road) {
                                    "lan" -> "متصل — وای‌فای (مستقیم)" to Good
                                    "bale" -> "متصل — از راه بله" to Accent
                                    "offline" -> "بدون اتصال" to Bad
                                    else -> "در حال اتصال…" to Dim
                                }
                                Text(txt, fontSize = 12.sp, color = col, maxLines = 1)
                            }
                        }
                    }
                },
                actions = {
                    IconButton(onClick = { menu = true }) { Icon(Icons.Filled.MoreVert, "منو", tint = Color.White) }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(text = { Text("اسکن کد جفت‌کردن") }, onClick = { menu = false; a.scan() })
                        if (paired) {
                            DropdownMenuItem(text = { Text((if (keep) "✓ " else "") + "همیشه متصل (پیام‌های کامپیوتر در پس‌زمینه)") }, onClick = {
                                keep = !keep; Engine.prefs.keepAlive = keep; menu = false
                                if (keep) Engine.startService()
                            })
                            DropdownMenuItem(text = { Text("پاک کردن گفت‌وگو") }, onClick = { menu = false; Engine.store.clear() })
                            DropdownMenuItem(text = { Text("جدا کردن این گوشی") }, onClick = { menu = false; Engine.unpair(); Toast.makeText(ctx, "جدا شد", Toast.LENGTH_SHORT).show() })
                        }
                    }
                },
            )
        },
    ) { pad ->
        Box(Modifier.padding(pad).fillMaxSize()) {
            if (!paired) PairScreen(a) else Chat(a)
        }
    }
}

@Composable
fun PairScreen(a: Actions) {
    Column(Modifier.fillMaxSize().padding(28.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        Box(Modifier.size(96.dp).clip(CircleShape).background(Mine), contentAlignment = Alignment.Center) {
            Icon(Icons.Filled.QrCodeScanner, null, tint = Color.White, modifier = Modifier.size(48.dp))
        }
        Spacer(Modifier.height(20.dp))
        Text("وینک‌فون", fontSize = 26.sp, fontWeight = FontWeight.Bold, color = Color.White)
        Spacer(Modifier.height(8.dp))
        Text("متن، عکس، ویدیو و فایل بین گوشی و کامپیوتر — روی یک وای‌فای مستقیم، جای دیگر از راه بله و رمزنگاری‌شده.", color = Dim, textAlign = TextAlign.Center, fontSize = 14.sp)
        Spacer(Modifier.height(24.dp))
        Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(Bar).padding(16.dp)) {
            Text("۱. در وینکِ کامپیوتر، دکمه‌ی گوشی 📱 را در نوار بزن.", color = Color.White, fontSize = 14.sp)
            Spacer(Modifier.height(8.dp))
            Text("۲. دکمه‌ی زیر را بزن و کد QR را اسکن کن. همین!", color = Color.White, fontSize = 14.sp)
        }
        Spacer(Modifier.height(24.dp))
        Button(onClick = a.scan, colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = Bg), modifier = Modifier.fillMaxWidth().height(52.dp), shape = RoundedCornerShape(14.dp)) {
            Icon(Icons.Filled.QrCodeScanner, null); Spacer(Modifier.width(8.dp)); Text("اسکن کد", fontWeight = FontWeight.Bold, fontSize = 16.sp)
        }
    }
}

private sealed class Row2 { data class Day(val label: String, val key: String) : Row2(); data class Item(val m: Msg) : Row2() }

@Composable
fun Chat(a: Actions) {
    val msgs by Engine.store.msgs.collectAsState()
    val rows = remember(msgs) {
        val out = mutableListOf<Row2>()
        var last = -1
        for (m in msgs) {
            val k = dayKey(m.at)
            if (k != last) { out += Row2.Day(dayLabel(m.at), "d$k"); last = k }
            out += Row2.Item(m)
        }
        out.reversed()
    }
    Column(Modifier.fillMaxSize().imePadding()) {
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), reverseLayout = true, contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 10.dp, vertical = 8.dp)) {
            items(rows, key = { r -> when (r) { is Row2.Day -> r.key; is Row2.Item -> r.m.id } }) { r ->
                when (r) {
                    is Row2.Day -> Box(Modifier.fillMaxWidth().padding(vertical = 6.dp), contentAlignment = Alignment.Center) {
                        Text(r.label, fontSize = 12.sp, color = Dim, modifier = Modifier.clip(RoundedCornerShape(10.dp)).background(Bar).padding(horizontal = 12.dp, vertical = 3.dp))
                    }
                    is Row2.Item -> Bubble(r.m)
                }
            }
            if (msgs.isEmpty()) item {
                Box(Modifier.fillMaxWidth().padding(40.dp), contentAlignment = Alignment.Center) {
                    Text("هنوز پیامی نیست. چیزی بفرست — یا از هر اپی «اشتراک‌گذاری ← Wink» را بزن.", color = Dim, textAlign = TextAlign.Center)
                }
            }
        }
        InputBar(a)
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Bubble(m: Msg) {
    val ctx = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    if (m.kind == "hello") {
        Box(Modifier.fillMaxWidth().padding(vertical = 4.dp), contentAlignment = Alignment.Center) {
            Text("این گوشی با کامپیوتر جفت شد", fontSize = 12.sp, color = Dim)
        }
        return
    }
    Row(Modifier.fillMaxWidth().padding(vertical = 3.dp), horizontalArrangement = if (m.mine) Arrangement.Start else Arrangement.End) {
        Box {
            Column(
                Modifier.widthIn(max = 290.dp)
                    .clip(RoundedCornerShape(16.dp))
                    .background(if (m.st == "failed") Color(0xFF3A1D22) else if (m.mine) Mine else Theirs)
                    .combinedClickable(
                        onClick = { if (m.kind == "file" && (m.mine || m.st == "done")) Files.open(ctx, m) },
                        onLongClick = { menu = true },
                    )
                    .padding(if (m.kind == "file" && (m.isImage || m.isVideo) && m.uri.isNotEmpty()) 4.dp else 10.dp),
            ) {
                when {
                    m.kind == "text" -> Text(m.text, color = Color.White, fontSize = 15.sp)
                    (m.isImage || m.isVideo) && m.uri.isNotEmpty() && (m.mine || m.st == "done") -> Box(contentAlignment = Alignment.Center) {
                        AsyncImage(model = m.uri, contentDescription = m.name, contentScale = ContentScale.Crop,
                            modifier = Modifier.width(240.dp).heightIn(min = 120.dp, max = 320.dp).clip(RoundedCornerShape(13.dp)))
                        if (m.isVideo) Icon(Icons.Filled.PlayCircle, null, tint = Color.White, modifier = Modifier.size(48.dp))
                    }
                    else -> Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(42.dp).clip(CircleShape).background(Accent.copy(alpha = .25f)), contentAlignment = Alignment.Center) {
                            Icon(if (m.isImage) Icons.Filled.PhotoLibrary else if (m.isVideo) Icons.Filled.Videocam else Icons.AutoMirrored.Filled.InsertDriveFile, null, tint = Color.White)
                        }
                        Spacer(Modifier.width(10.dp))
                        Column {
                            Text(m.name, color = Color.White, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(sizeText(m.size) + if (m.st == "sending" || m.st == "receiving") " · ${m.p}٪" else "", color = Dim, fontSize = 12.sp)
                        }
                    }
                }
                if (m.st == "sending" || m.st == "receiving") {
                    Spacer(Modifier.height(6.dp))
                    LinearProgressIndicator(progress = { m.p / 100f }, modifier = Modifier.fillMaxWidth().height(3.dp).clip(RoundedCornerShape(2.dp)), color = Accent, trackColor = Color.White.copy(alpha = .15f))
                }
                if (m.st == "failed" && m.why.isNotEmpty()) Text(m.why, color = Bad, fontSize = 11.sp, maxLines = 2)
                Row(Modifier.align(Alignment.End).padding(horizontal = 4.dp, vertical = 1.dp), verticalAlignment = Alignment.CenterVertically) {
                    val via = when (m.via) { "lan" -> "Wi‑Fi · "; "bale" -> "بله · "; else -> "" }
                    Text(via + clock(m.at), color = Color.White.copy(alpha = .6f), fontSize = 11.sp)
                    if (m.mine) {
                        Spacer(Modifier.width(4.dp))
                        val (ic, tint) = when (m.st) {
                            "delivered" -> Icons.Filled.DoneAll to Good
                            "sent" -> Icons.Filled.Done to Color.White.copy(alpha = .7f)
                            "failed" -> Icons.Filled.ErrorOutline to Bad
                            else -> Icons.Filled.Schedule to Color.White.copy(alpha = .6f)
                        }
                        Icon(ic, null, tint = tint, modifier = Modifier.size(14.dp))
                    }
                }
            }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                if (m.kind == "text") DropdownMenuItem(text = { Text("کپی") }, onClick = {
                    menu = false
                    (ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("wink", m.text))
                })
                if (m.kind == "file" && m.uri.isNotEmpty()) DropdownMenuItem(text = { Text("باز کردن") }, onClick = { menu = false; Files.open(ctx, m) })
                DropdownMenuItem(text = { Text("اشتراک‌گذاری") }, onClick = { menu = false; Files.share(ctx, m) })
                if (m.mine && m.st == "failed") DropdownMenuItem(text = { Text("دوباره بفرست") }, onClick = { menu = false; Engine.retry(m.id) })
                DropdownMenuItem(text = { Text("حذف از گفت‌وگو") }, onClick = { menu = false; Engine.delete(m.id) })
            }
        }
    }
}

@Composable
fun InputBar(a: Actions) {
    var text by rememberSaveable { mutableStateOf("") }
    var attach by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().background(Bar).padding(horizontal = 6.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Box {
            IconButton(onClick = { attach = true }) { Icon(Icons.Filled.AttachFile, "پیوست", tint = Dim) }
            DropdownMenu(expanded = attach, onDismissRequest = { attach = false }) {
                DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.PhotoLibrary, null) }, text = { Text("عکس و ویدیو از گالری") }, onClick = { attach = false; a.gallery() })
                DropdownMenuItem(leadingIcon = { Icon(Icons.AutoMirrored.Filled.InsertDriveFile, null) }, text = { Text("فایل") }, onClick = { attach = false; a.files() })
                DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.PhotoCamera, null) }, text = { Text("گرفتن عکس") }, onClick = { attach = false; a.photo() })
                DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.Videocam, null) }, text = { Text("گرفتن فیلم") }, onClick = { attach = false; a.video() })
            }
        }
        TextField(
            value = text, onValueChange = { text = it },
            modifier = Modifier.weight(1f),
            placeholder = { Text("پیام به کامپیوتر…", color = Dim) },
            maxLines = 5,
            shape = RoundedCornerShape(20.dp),
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Bg, unfocusedContainerColor = Bg,
                focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
                focusedTextColor = Color.White, unfocusedTextColor = Color.White, cursorColor = Accent,
            ),
        )
        IconButton(onClick = { if (text.isNotBlank()) { Engine.sendText(text); text = "" } }, enabled = text.isNotBlank()) {
            Icon(Icons.AutoMirrored.Filled.Send, "ارسال", tint = if (text.isNotBlank()) Accent else Dim)
        }
    }
}
