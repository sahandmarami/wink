package app.wink.phone

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import android.widget.Toast
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import coil.compose.AsyncImage
import kotlinx.coroutines.launch
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

class Actions(
    val scan: () -> Unit,
    val gallery: () -> Unit,
    val files: () -> Unit,
    val photo: () -> Unit,
    val video: () -> Unit,
    val scanShare: () -> Unit,
    val pickShareFiles: () -> Unit,
    val askPerms: (Array<String>, (Boolean) -> Unit) -> Unit,
)

private val fa = Locale("fa")
private fun clock(at: Long) = SimpleDateFormat("HH:mm", fa).format(Date(at))
private fun dayKey(at: Long): Int { val c = Calendar.getInstance().apply { timeInMillis = at }; return c.get(Calendar.YEAR) * 1000 + c.get(Calendar.DAY_OF_YEAR) }
private fun dayLabel(at: Long): String {
    val k = dayKey(at); val now = System.currentTimeMillis()
    return when (k) {
        dayKey(now) -> "امروز"
        dayKey(now - 86_400_000L) -> "دیروز"
        else -> SimpleDateFormat("EEEE d MMMM", fa).format(Date(at))
    }
}
fun sizeText(n: Long): String = when {
    n < 0 -> ""
    n < 1024 -> "$n B"
    n < 1024 * 1024 -> "${n / 1024} KB"
    n < 1024L * 1024 * 1024 -> String.format(Locale.US, "%.1f MB", n / 1048576.0)
    else -> String.format(Locale.US, "%.2f GB", n / 1073741824.0)
}

// ------------------------------------------------------------------ the app frame: chat · share · settings
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun App(a: Actions) {
    val w = LocalW.current
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val ime = WindowInsets.isImeVisible
    // a tapped message notification always lands on the chat
    val openChat by Health.openChat.collectAsState()
    LaunchedEffect(openChat) { if (openChat > 0) tab = 0 }
    Scaffold(
        containerColor = w.bg,
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        bottomBar = {
            AnimatedVisibility(visible = !ime, enter = fadeIn(), exit = fadeOut()) {
                NavigationBar(containerColor = w.bar, tonalElevation = 0.dp) {
                    val items = listOf(Triple("گفت‌وگو", Icons.Filled.Forum, 0), Triple("اشتراک", Icons.Filled.SwapHoriz, 1), Triple("تنظیمات", Icons.Filled.Settings, 2))
                    for ((label, icon, i) in items) {
                        NavigationBarItem(
                            selected = tab == i, onClick = { tab = i },
                            icon = { Icon(icon, label) }, label = { Text(label, fontSize = 12.sp) },
                            colors = NavigationBarItemDefaults.colors(selectedIconColor = w.accent, selectedTextColor = w.accent, indicatorColor = w.accent.copy(alpha = .16f), unselectedIconColor = w.dim, unselectedTextColor = w.dim),
                        )
                    }
                }
            }
        },
    ) { pad ->
        Box(Modifier.padding(pad).fillMaxSize()) {
            when (tab) {
                0 -> ChatTab(a) { tab = 1 }
                1 -> ShareTab(a)
                else -> SettingsTab(a)
            }
        }
    }
}

// ------------------------------------------------------------------ chat
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatTab(a: Actions, openShare: () -> Unit) {
    val w = LocalW.current
    val paired by Engine.paired.collectAsState()
    val road by Engine.road.collectAsState()
    val pc by Engine.pcName.collectAsState()
    val ctx = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        TopAppBar(
            colors = TopAppBarDefaults.topAppBarColors(containerColor = w.bar, titleContentColor = w.text),
            title = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(40.dp).clip(CircleShape).background(Brush.linearGradient(listOf(w.accent, w.accent.copy(alpha = .6f)))), contentAlignment = Alignment.Center) {
                        Icon(Icons.Filled.Computer, null, tint = Color.White, modifier = Modifier.size(21.dp))
                    }
                    Spacer(Modifier.width(11.dp))
                    Column {
                        Text(if (paired) pc.ifEmpty { "کامپیوتر" } else "وینک", fontSize = 17.sp, fontWeight = FontWeight.Bold, maxLines = 1, color = w.text)
                        if (paired) {
                            val (txt, col) = when (road) {
                                "lan" -> "آنلاین · وای‌فای مستقیم" to w.good
                                "bale" -> "آنلاین · از راه بله" to w.accent
                                "offline" -> "بدون اتصال" to w.bad
                                else -> "در حال اتصال…" to w.dim
                            }
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Box(Modifier.size(7.dp).clip(CircleShape).background(col))
                                Spacer(Modifier.width(5.dp))
                                Text(txt, fontSize = 12.sp, color = col, maxLines = 1)
                            }
                        } else Text("گفت‌وگو با کامپیوتر", fontSize = 12.sp, color = w.dim)
                    }
                }
            },
            actions = {
                IconButton(onClick = { menu = true }) { Icon(Icons.Filled.MoreVert, "منو", tint = w.text) }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.QrCodeScanner, null) }, text = { Text("اسکن کد جفت‌کردن") }, onClick = { menu = false; a.scan() })
                    if (paired) {
                        DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.Refresh, null) }, text = { Text("بررسی پیام‌های تازه") }, onClick = { menu = false; CheckWorker.now(ctx) })
                        DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.DeleteSweep, null) }, text = { Text("پاک کردن گفت‌وگو") }, onClick = { menu = false; Engine.store.clear() })
                    }
                }
            },
        )
        val up by Updater.state.collectAsState()
        val scope = rememberCoroutineScope()
        (up as? Updater.St.Available)?.let { av ->
            Row(Modifier.fillMaxWidth().background(w.accent).clickable { scope.launch { Updater.install(ctx) } }.padding(horizontal = 14.dp, vertical = 9.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Filled.SystemUpdate, null, tint = Color.White)
                Spacer(Modifier.width(10.dp))
                Text("نسخه‌ی ${av.version} وینک آماده است — برای نصب بزن", color = Color.White, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
            }
        }
        (up as? Updater.St.Downloading)?.let { d -> LinearProgressIndicator(progress = { d.p / 100f }, modifier = Modifier.fillMaxWidth().height(3.dp), color = w.accent) }
        if (paired) {
            val notifOk by Health.notifOk.collectAsState()
            val batteryOk by Health.batteryOk.collectAsState()
            var batteryClosed by remember { mutableStateOf(Engine.prefs.batteryHintClosed) }
            if (!notifOk && Engine.prefs.notify) {
                HintBar(Icons.Filled.NotificationsOff, "اعلان‌های وینک خاموش است؛ پیام‌های کامپیوتر خبر نمی‌دهند. برای روشن کردن بزن", w.bad, onClick = { askNotifications(ctx, a) })
            } else if (!batteryOk && Engine.prefs.keepAlive && !batteryClosed) {
                HintBar(Icons.Filled.BatteryAlert, "تا اندروید وینک را در پس‌زمینه نخواباند و پیام‌ها فوری برسند، محدودیت باتری را بردار. بزن", w.accent,
                    onClick = { Health.askBattery(ctx) }, onClose = { batteryClosed = true; Engine.prefs.batteryHintClosed = true })
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            Wallpaper()
            if (!paired) PairScreen(a, openShare) else Chat(a)
        }
    }
}

/** A one-line banner under the chat bar (notifications off, battery limit). */
@Composable
fun HintBar(icon: ImageVector, text: String, color: Color, onClick: () -> Unit, onClose: (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth().background(color).clickable(onClick = onClick).padding(start = 14.dp, end = 4.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, tint = Color.White)
        Spacer(Modifier.width(10.dp))
        Text(text, color = Color.White, fontSize = 13.sp, lineHeight = 18.sp, modifier = Modifier.weight(1f))
        if (onClose != null) IconButton(onClick = onClose) { Icon(Icons.Filled.Close, "بستن", tint = Color.White) }
        else Spacer(Modifier.width(10.dp))
    }
}

/** Android 13+: ask for POST_NOTIFICATIONS; if it was refused for good (or the app switch / channel is
 *  off), open Wink's notification settings instead. */
fun askNotifications(ctx: Context, a: Actions) {
    if (Build.VERSION.SDK_INT >= 33 && androidx.core.content.ContextCompat.checkSelfPermission(ctx, android.Manifest.permission.POST_NOTIFICATIONS) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
        a.askPerms(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS)) { ok ->
            Health.refresh(ctx)
            if (!ok || !Notifier.canShow(ctx)) Health.notifSettings(ctx)
        }
    } else Health.notifSettings(ctx)
}

/** The chat background: a soft two-tone gradient with a faint dot pattern (can be switched off). */
@Composable
fun Wallpaper() {
    val w = LocalW.current
    val on = Look.wallpaper
    Canvas(Modifier.fillMaxSize()) {
        drawRect(Brush.verticalGradient(listOf(w.wall1, w.wall2)))
        if (on) {
            val step = 26.dp.toPx()
            val dot = Color(if (w.dark) 0x14FFFFFF else 0x12000000)
            var y = step / 2; var row = 0
            while (y < size.height) {
                var x = if (row % 2 == 0) step / 2 else step
                while (x < size.width) { drawCircle(dot, radius = 1.6.dp.toPx(), center = Offset(x, y)); x += step }
                y += step; row++
            }
        }
    }
}

@Composable
fun PairScreen(a: Actions, openShare: () -> Unit) {
    val w = LocalW.current
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(26.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        Image(painterResource(R.drawable.wink_logo), null, modifier = Modifier.size(112.dp))
        Spacer(Modifier.height(16.dp))
        Text("وینک", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = w.text)
        Spacer(Modifier.height(6.dp))
        Text("متن، عکس، ویدیو و فایل بین گوشی و کامپیوتر — روی یک وای‌فای مستقیم، جای دیگر از راه بله و رمزنگاری‌شده.", color = w.dim, textAlign = TextAlign.Center, fontSize = 14.sp)
        Spacer(Modifier.height(22.dp))
        Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(18.dp)).background(w.card).padding(16.dp)) {
            Step("۱", "در وینکِ کامپیوتر، دکمه‌ی گوشی 📱 را در نوار بزن.")
            Spacer(Modifier.height(10.dp))
            Step("۲", "دکمه‌ی زیر را بزن و کد QR را اسکن کن. همین!")
        }
        Spacer(Modifier.height(22.dp))
        Button(onClick = a.scan, colors = ButtonDefaults.buttonColors(containerColor = w.accent, contentColor = Color.White), modifier = Modifier.fillMaxWidth().height(54.dp), shape = RoundedCornerShape(16.dp)) {
            Icon(Icons.Filled.QrCodeScanner, null); Spacer(Modifier.width(8.dp)); Text("اسکن کد", fontWeight = FontWeight.Bold, fontSize = 16.sp)
        }
        Spacer(Modifier.height(10.dp))
        TextButton(onClick = openShare) { Text("فرستادن به یک گوشی دیگر (بدون کامپیوتر)", color = w.accent) }
    }
}

@Composable
private fun Step(n: String, t: String) {
    val w = LocalW.current
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(28.dp).clip(CircleShape).background(w.accent.copy(alpha = .18f)), contentAlignment = Alignment.Center) { Text(n, color = w.accent, fontWeight = FontWeight.Bold) }
        Spacer(Modifier.width(10.dp))
        Text(t, color = w.text, fontSize = 14.sp)
    }
}

private sealed class Row2 { data class Day(val label: String, val key: String) : Row2(); data class Item(val m: Msg, val tail: Boolean) : Row2() }

@Composable
fun Chat(a: Actions) {
    val w = LocalW.current
    val msgs by Engine.store.msgs.collectAsState()
    var viewer by remember { mutableStateOf<Msg?>(null) }
    val rows = remember(msgs) {
        val out = mutableListOf<Row2>()
        var last = -1
        msgs.forEachIndexed { i, m ->
            val k = dayKey(m.at)
            if (k != last) { out += Row2.Day(dayLabel(m.at), "d$k"); last = k }
            val next = msgs.getOrNull(i + 1)
            val tail = next == null || next.mine != m.mine || dayKey(next.at) != k || next.kind == "hello"
            out += Row2.Item(m, tail)
        }
        out.reversed()
    }
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    // a new message (mine, or one arriving while at the bottom) brings the view down to it
    LaunchedEffect(msgs.size) { if (list.firstVisibleItemIndex <= 2) list.animateScrollToItem(0) }
    Column(Modifier.fillMaxSize().imePadding()) {
        Box(Modifier.weight(1f).fillMaxWidth()) {
            LazyColumn(Modifier.fillMaxSize(), state = list, reverseLayout = true, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 8.dp)) {
                items(rows, key = { r -> when (r) { is Row2.Day -> r.key; is Row2.Item -> r.m.id } }) { r ->
                    Box(Modifier.animateItem()) {
                        when (r) {
                            is Row2.Day -> Box(Modifier.fillMaxWidth().padding(vertical = 8.dp), contentAlignment = Alignment.Center) {
                                Text(r.label, fontSize = 12.sp, color = Color.White, fontWeight = FontWeight.Medium, modifier = Modifier.clip(RoundedCornerShape(12.dp)).background(w.chip).padding(horizontal = 12.dp, vertical = 3.dp))
                            }
                            is Row2.Item -> Bubble(r.m, r.tail) { viewer = it }
                        }
                    }
                }
                if (msgs.isEmpty()) item {
                    Box(Modifier.fillMaxWidth().padding(40.dp), contentAlignment = Alignment.Center) {
                        Column(Modifier.clip(RoundedCornerShape(18.dp)).background(w.chip).padding(18.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                            Text("👋", fontSize = 34.sp)
                            Spacer(Modifier.height(6.dp))
                            Text("هنوز پیامی نیست.\nچیزی بفرست — یا از هر اپی «اشتراک‌گذاری ← Wink» را بزن.", color = Color.White, textAlign = TextAlign.Center, fontSize = 14.sp)
                        }
                    }
                }
            }
            val away by remember { derivedStateOf { list.firstVisibleItemIndex > 3 } }
            androidx.compose.animation.AnimatedVisibility(away, Modifier.align(Alignment.BottomStart).padding(14.dp), enter = scaleIn() + fadeIn(), exit = scaleOut() + fadeOut()) {
                SmallFloatingActionButton(onClick = { scope.launch { list.animateScrollToItem(0) } }, containerColor = w.bar, contentColor = w.text, shape = CircleShape) {
                    Icon(Icons.Filled.KeyboardArrowDown, "پایین")
                }
            }
        }
        InputBar(a)
    }
    viewer?.let { m -> Viewer(m) { viewer = null } }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Bubble(m: Msg, tail: Boolean, view: (Msg) -> Unit) {
    val w = LocalW.current
    val ctx = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    if (m.kind == "hello") {
        Box(Modifier.fillMaxWidth().padding(vertical = 6.dp), contentAlignment = Alignment.Center) {
            Text("این گوشی با کامپیوتر جفت شد ✓", fontSize = 12.sp, color = Color.White, modifier = Modifier.clip(RoundedCornerShape(12.dp)).background(w.chip).padding(horizontal = 12.dp, vertical = 3.dp))
        }
        return
    }
    val media = m.kind == "file" && (m.isImage || m.isVideo) && m.uri.isNotEmpty() && (m.mine || m.st == "done")
    val fg = if (m.mine) w.onMine else w.text
    val sub = fg.copy(alpha = .62f)
    val bg = if (m.st == "failed") Color(if (w.dark) 0xFF4A1F27 else 0xFFFDE2E4) else if (m.mine) w.mine else w.theirs
    val shape = BubbleShape(m.mine, tail)
    Row(Modifier.fillMaxWidth().padding(top = 1.dp, bottom = if (tail) 5.dp else 1.dp), horizontalArrangement = if (m.mine) Arrangement.Start else Arrangement.End) {
        Box {
            Column(
                Modifier.widthIn(max = 300.dp)
                    .clip(shape)
                    .background(bg)
                    .combinedClickable(
                        onClick = {
                            if (m.kind == "file" && (m.mine || m.st == "done")) { if (m.isImage) view(m) else Files.open(ctx, m) }
                        },
                        onLongClick = { menu = true },
                    )
                    .padding(start = if (m.mine) 7.dp else 0.dp, end = if (m.mine) 0.dp else 7.dp)
                    .padding(if (media) 3.dp else 0.dp)
                    .padding(horizontal = if (media) 0.dp else 11.dp, vertical = if (media) 0.dp else 7.dp),
            ) {
                when {
                    m.kind == "text" -> Text(m.text, color = fg, fontSize = 15.5.sp, lineHeight = 22.sp)
                    media -> Box(contentAlignment = Alignment.Center) {
                        AsyncImage(model = m.uri, contentDescription = m.name, contentScale = ContentScale.Crop,
                            modifier = Modifier.width(250.dp).heightIn(min = 140.dp, max = 330.dp).clip(RoundedCornerShape(14.dp)))
                        if (m.isVideo) Box(Modifier.size(52.dp).clip(CircleShape).background(Color(0x88000000)), contentAlignment = Alignment.Center) {
                            Icon(Icons.Filled.PlayArrow, null, tint = Color.White, modifier = Modifier.size(32.dp))
                        }
                    }
                    else -> Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(46.dp).clip(CircleShape).background(if (m.mine) w.onMine.copy(alpha = .14f) else w.accent), contentAlignment = Alignment.Center) {
                            Icon(if (m.isImage) Icons.Filled.Image else if (m.isVideo) Icons.Filled.Movie else Icons.AutoMirrored.Filled.InsertDriveFile, null, tint = if (m.mine) fg else Color.White)
                        }
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.widthIn(max = 200.dp)) {
                            Text(m.name, color = fg, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(sizeText(m.size) + if (m.st == "sending" || m.st == "receiving") " · ${m.p}٪" else "", color = sub, fontSize = 12.sp)
                        }
                    }
                }
                if (m.st == "sending" || m.st == "receiving") {
                    Spacer(Modifier.height(6.dp))
                    LinearProgressIndicator(progress = { m.p / 100f }, modifier = Modifier.fillMaxWidth().padding(horizontal = if (media) 6.dp else 0.dp).height(3.dp).clip(RoundedCornerShape(2.dp)), color = if (m.mine) fg else w.accent, trackColor = fg.copy(alpha = .15f))
                }
                if (m.st == "failed" && m.why.isNotEmpty()) Text(m.why, color = w.bad, fontSize = 11.sp, maxLines = 2, modifier = Modifier.padding(horizontal = if (media) 6.dp else 0.dp))
                Row(Modifier.align(Alignment.End).padding(horizontal = if (media) 6.dp else 0.dp, vertical = 1.dp), verticalAlignment = Alignment.CenterVertically) {
                    val via = when (m.via) { "lan" -> "Wi‑Fi · "; "bale" -> "بله · "; else -> "" }
                    Text(via + clock(m.at), color = sub, fontSize = 11.sp)
                    if (m.mine) {
                        Spacer(Modifier.width(3.dp))
                        val (ic, tint) = when (m.st) {
                            "delivered" -> Icons.Filled.DoneAll to (if (w.dark) w.good else w.accent)
                            "sent" -> Icons.Filled.Done to sub
                            "failed" -> Icons.Filled.ErrorOutline to w.bad
                            else -> Icons.Filled.Schedule to sub
                        }
                        Icon(ic, null, tint = tint, modifier = Modifier.size(15.dp))
                    }
                }
            }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                if (m.kind == "text") DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.ContentCopy, null) }, text = { Text("کپی") }, onClick = {
                    menu = false
                    (ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("wink", m.text))
                    Toast.makeText(ctx, "کپی شد", Toast.LENGTH_SHORT).show()
                })
                if (m.kind == "file" && m.uri.isNotEmpty()) DropdownMenuItem(leadingIcon = { Icon(Icons.AutoMirrored.Filled.InsertDriveFile, null) }, text = { Text("باز کردن") }, onClick = { menu = false; Files.open(ctx, m) })
                DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.Share, null) }, text = { Text("اشتراک‌گذاری") }, onClick = { menu = false; Files.share(ctx, m) })
                if (m.mine && m.st == "failed") DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.Replay, null) }, text = { Text("دوباره بفرست") }, onClick = { menu = false; Engine.retry(m.id) })
                DropdownMenuItem(leadingIcon = { Icon(Icons.Filled.Delete, null) }, text = { Text("حذف از گفت‌وگو") }, onClick = { menu = false; Engine.delete(m.id) })
            }
        }
    }
}

/** Full-screen photo viewer: pinch to zoom, drag to move, double-tap-free and simple. */
@Composable
fun Viewer(m: Msg, close: () -> Unit) {
    val ctx = LocalContext.current
    var scale by remember { mutableFloatStateOf(1f) }
    var off by remember { mutableStateOf(Offset.Zero) }
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            AsyncImage(
                model = m.uri, contentDescription = m.name, contentScale = ContentScale.Fit,
                modifier = Modifier.fillMaxSize()
                    .pointerInput(Unit) {
                        detectTransformGestures { _, pan, zoom, _ ->
                            scale = (scale * zoom).coerceIn(1f, 6f)
                            off = if (scale > 1f) off + pan else Offset.Zero
                        }
                    }
                    .graphicsLayer(scaleX = scale, scaleY = scale, translationX = off.x, translationY = off.y),
            )
            Row(Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color(0xAA000000), Color.Transparent))).statusBarsPadding().padding(6.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = close) { Icon(Icons.Filled.Close, "بستن", tint = Color.White) }
                Text(m.name, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                IconButton(onClick = { Files.share(ctx, m) }) { Icon(Icons.Filled.Share, "اشتراک", tint = Color.White) }
                IconButton(onClick = { Files.open(ctx, m) }) { Icon(Icons.Filled.OpenInNew, "باز کردن", tint = Color.White) }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun InputBar(a: Actions) {
    val w = LocalW.current
    var text by rememberSaveable { mutableStateOf("") }
    var sheet by remember { mutableStateOf(false) }
    val has = text.isNotBlank()
    val rot by animateFloatAsState(if (sheet) 45f else 0f, label = "attach")
    Row(Modifier.fillMaxWidth().background(w.bar).padding(horizontal = 6.dp, vertical = 6.dp), verticalAlignment = Alignment.Bottom) {
        IconButton(onClick = { sheet = true }) { Icon(Icons.Filled.AttachFile, "پیوست", tint = w.dim, modifier = Modifier.graphicsLayer(rotationZ = rot)) }
        TextField(
            value = text, onValueChange = { text = it },
            modifier = Modifier.weight(1f),
            placeholder = { Text("پیام…", color = w.dim) },
            maxLines = 6,
            shape = RoundedCornerShape(22.dp),
            colors = TextFieldDefaults.colors(
                focusedContainerColor = w.card, unfocusedContainerColor = w.card,
                focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
                focusedTextColor = w.text, unfocusedTextColor = w.text, cursorColor = w.accent,
            ),
        )
        Spacer(Modifier.width(6.dp))
        val send by animateFloatAsState(if (has) 1f else 0.82f, label = "send")
        Box(
            Modifier.size(50.dp).graphicsLayer(scaleX = send, scaleY = send).clip(CircleShape).background(if (has) w.accent else w.card)
                .clickable(enabled = has) { Engine.sendText(text); text = "" },
            contentAlignment = Alignment.Center,
        ) { Icon(Icons.AutoMirrored.Filled.Send, "ارسال", tint = if (has) Color.White else w.dim) }
    }
    if (sheet) {
        ModalBottomSheet(onDismissRequest = { sheet = false }, containerColor = w.bar) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 18.dp).padding(bottom = 28.dp)) {
                Text("فرستادن به کامپیوتر", color = w.text, fontWeight = FontWeight.Bold, fontSize = 16.sp)
                Spacer(Modifier.height(16.dp))
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                    AttachBtn("گالری", Icons.Filled.PhotoLibrary, Color(0xFF3390EC)) { sheet = false; a.gallery() }
                    AttachBtn("فایل", Icons.AutoMirrored.Filled.InsertDriveFile, Color(0xFFF08A24)) { sheet = false; a.files() }
                    AttachBtn("دوربین", Icons.Filled.PhotoCamera, Color(0xFFE84393)) { sheet = false; a.photo() }
                    AttachBtn("فیلم", Icons.Filled.Videocam, Color(0xFF22B573)) { sheet = false; a.video() }
                }
            }
        }
    }
}

@Composable
private fun AttachBtn(label: String, icon: ImageVector, color: Color, onClick: () -> Unit) {
    val w = LocalW.current
    Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.clip(RoundedCornerShape(14.dp)).clickable(onClick = onClick).padding(6.dp)) {
        Box(Modifier.size(58.dp).clip(CircleShape).background(color), contentAlignment = Alignment.Center) { Icon(icon, null, tint = Color.White, modifier = Modifier.size(28.dp)) }
        Spacer(Modifier.height(6.dp))
        Text(label, color = w.text, fontSize = 13.sp)
    }
}

// ------------------------------------------------------------------ settings
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsTab(a: Actions) {
    val w = LocalW.current
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val paired by Engine.paired.collectAsState()
    val pc by Engine.pcName.collectAsState()
    val road by Engine.road.collectAsState()
    val up by Updater.state.collectAsState()
    var keep by remember { mutableStateOf(Engine.prefs.keepAlive) }
    var notify by remember { mutableStateOf(Engine.prefs.notify) }
    var auto by remember { mutableStateOf(Engine.prefs.autoUpdate) }
    var askUnpair by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        TopAppBar(colors = TopAppBarDefaults.topAppBarColors(containerColor = w.bar, titleContentColor = w.text), title = { Text("تنظیمات", fontWeight = FontWeight.Bold) })
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(14.dp)) {
            Section("ظاهر") {
                Text("رنگ", color = w.dim, fontSize = 13.sp)
                Spacer(Modifier.height(8.dp))
                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    PALS.forEachIndexed { i, p ->
                        Box(
                            Modifier.size(40.dp).clip(CircleShape).background(p.accent)
                                .border(if (Look.pal == i) 3.dp else 0.dp, if (Look.pal == i) w.text else Color.Transparent, CircleShape)
                                .clickable { Look.setPalette(i) },
                            contentAlignment = Alignment.Center,
                        ) { if (Look.pal == i) Icon(Icons.Filled.Check, null, tint = Color.White) }
                    }
                }
                Spacer(Modifier.height(4.dp))
                Text(PALS.getOrElse(Look.pal) { PALS[1] }.name, color = w.dim, fontSize = 12.sp)
                Spacer(Modifier.height(12.dp))
                Text("حالت", color = w.dim, fontSize = 13.sp)
                Spacer(Modifier.height(8.dp))
                Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(w.bg).padding(3.dp)) {
                    for ((k, label) in listOf("system" to "خودکار", "dark" to "تیره", "light" to "روشن")) {
                        val on = Look.mode == k
                        Box(Modifier.weight(1f).clip(RoundedCornerShape(10.dp)).background(if (on) w.accent else Color.Transparent).clickable { Look.pickMode(k) }.padding(vertical = 9.dp), contentAlignment = Alignment.Center) {
                            Text(label, color = if (on) Color.White else w.text, fontWeight = if (on) FontWeight.Bold else FontWeight.Normal)
                        }
                    }
                }
                SwitchRow("طرح پس‌زمینه‌ی گفت‌وگو", null, Look.wallpaper) { Look.setWall(it) }
            }
            Section("اتصال به کامپیوتر") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Filled.Computer, null, tint = w.accent)
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text(if (paired) pc.ifEmpty { "کامپیوتر" } else "جفت نشده", color = w.text, fontWeight = FontWeight.Medium)
                        Text(if (!paired) "کد QR پنل گوشیِ وینک را اسکن کن" else when (road) { "lan" -> "وای‌فای مستقیم"; "bale" -> "از راه بله (رمزنگاری‌شده)"; "offline" -> "بدون اتصال"; else -> "در حال اتصال…" }, color = w.dim, fontSize = 12.sp)
                    }
                    TextButton(onClick = a.scan) { Text(if (paired) "جفت دوباره" else "اسکن", color = w.accent) }
                }
                SwitchRow("دریافت فوری در پس‌زمینه", "روشن (پیشنهادی): پیام‌های کامپیوتر همان لحظه می‌رسند و اعلان می‌دهند؛ اندروید یک اعلان کوچک و بی‌صدا نگه می‌دارد که می‌توانی مخفی‌اش کنی (نگهش دار ← خاموش کردن «دریافت فوری در پس‌زمینه»). خاموش: فقط هر ۱۵ دقیقه یا بیشتر (در سامسونگ گاهی ساعت‌ها) یک بار بررسی می‌شود.", keep) {
                    keep = it; Engine.prefs.keepAlive = it
                    if (it) Engine.startService()
                }
                val batteryOk by Health.batteryOk.collectAsState()
                Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("کار در پس‌زمینه (باتری)", color = w.text)
                        Text(if (batteryOk) "آزاد ✓ — اندروید وینک را نمی‌خواباند" else "محدود — اندروید (به‌خصوص سامسونگ) ممکن است وینک را بخواباند و پیام‌ها دیر برسند", color = if (batteryOk) w.good else w.bad, fontSize = 12.sp, lineHeight = 18.sp)
                    }
                    if (!batteryOk) TextButton(onClick = { Health.askBattery(ctx) }) { Text("آزاد کن", color = w.accent) }
                }
                TextButton(onClick = { try { ctx.startActivity(Health.appDetails(ctx).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } catch (_: Exception) {} }) {
                    Text("سامسونگ: اطلاعات برنامه ← باتری ← «بدون محدودیت»", color = w.accent, fontSize = 13.sp)
                }
                if (paired) TextButton(onClick = { askUnpair = true }) { Text("جدا کردن این گوشی", color = w.bad) }
            }
            Section("اعلان‌ها") {
                SwitchRow("اعلان پیام‌های کامپیوتر", "وقتی وینکِ کامپیوتر چیزی می‌فرستد", notify) { notify = it; Engine.prefs.notify = it }
                val notifOk by Health.notifOk.collectAsState()
                Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("اجازه‌ی اعلان در اندروید", color = w.text)
                        Text(if (notifOk) "داده شده ✓" else "داده نشده — هیچ اعلانی دیده نمی‌شود", color = if (notifOk) w.good else w.bad, fontSize = 12.sp)
                    }
                    if (!notifOk) TextButton(onClick = { askNotifications(ctx, a) }) { Text("روشن کن", color = w.accent) }
                }
                TextButton(onClick = { Health.notifSettings(ctx) }) { Text("تنظیمات اعلان اندروید", color = w.accent) }
            }
            Section("به‌روزرسانی") {
                Text("نسخه‌ی ${Updater.currentName(ctx)} (${Updater.currentCode(ctx)})", color = w.text)
                SwitchRow("بررسی خودکار", "روزی یک بار نسخه‌ی تازه را نگاه می‌کند", auto) { auto = it; Engine.prefs.autoUpdate = it }
                Spacer(Modifier.height(6.dp))
                when (val s = up) {
                    is Updater.St.Checking -> Text("در حال بررسی…", color = w.dim)
                    is Updater.St.UpToDate -> Text("آخرین نسخه را داری ✓", color = w.good)
                    is Updater.St.Available -> Text("نسخه‌ی ${s.version} آماده است" + if (s.size > 0) " · ${sizeText(s.size)}" else "", color = w.accent, fontWeight = FontWeight.Bold)
                    is Updater.St.Downloading -> Column { Text("در حال دانلود… ${s.p}٪", color = w.dim); LinearProgressIndicator(progress = { s.p / 100f }, modifier = Modifier.fillMaxWidth().padding(top = 6.dp), color = w.accent) }
                    is Updater.St.Installing -> Text("اندروید برای نصب تأیید می‌خواهد…", color = w.dim)
                    is Updater.St.Failed -> Text(s.why, color = w.bad)
                    else -> {}
                }
                Spacer(Modifier.height(8.dp))
                Button(
                    onClick = { scope.launch { if (up is Updater.St.Available) Updater.install(ctx) else Updater.check(ctx) } },
                    enabled = up !is Updater.St.Checking && up !is Updater.St.Downloading,
                    colors = ButtonDefaults.buttonColors(containerColor = w.accent, contentColor = Color.White), shape = RoundedCornerShape(12.dp),
                ) { Text(if (up is Updater.St.Available) "دانلود و نصب" else "بررسی به‌روزرسانی") }
            }
            Section("درباره") {
                Text("وینک — ساخته‌ی سهند مرامی. پیام‌ها از راه بله با AES-256 رمزنگاری می‌شوند؛ روی یک وای‌فای، گوشی مستقیم با کامپیوتر حرف می‌زند.", color = w.dim, fontSize = 13.sp)
            }
            Spacer(Modifier.height(20.dp))
        }
    }
    if (askUnpair) AlertDialog(
        onDismissRequest = { askUnpair = false },
        confirmButton = { TextButton(onClick = { askUnpair = false; Engine.unpair(); Toast.makeText(ctx, "جدا شد", Toast.LENGTH_SHORT).show() }) { Text("جدا کن", color = w.bad) } },
        dismissButton = { TextButton(onClick = { askUnpair = false }) { Text("نه") } },
        title = { Text("جدا کردن گوشی؟") },
        text = { Text("برای وصل شدن دوباره باید کد QR را دوباره اسکن کنی.") },
    )
}

@Composable
fun Section(title: String, content: @Composable ColumnScope.() -> Unit) {
    val w = LocalW.current
    Text(title, color = w.accent, fontWeight = FontWeight.Bold, fontSize = 14.sp, modifier = Modifier.padding(start = 6.dp, top = 10.dp, bottom = 6.dp))
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(18.dp)).background(w.card).padding(14.dp), content = content)
}

@Composable
fun SwitchRow(title: String, sub: String?, on: Boolean, set: (Boolean) -> Unit) {
    val w = LocalW.current
    Row(Modifier.fillMaxWidth().clickable { set(!on) }.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, color = w.text)
            if (sub != null) Text(sub, color = w.dim, fontSize = 12.sp, lineHeight = 18.sp)
        }
        Spacer(Modifier.width(10.dp))
        Switch(checked = on, onCheckedChange = set, colors = SwitchDefaults.colors(checkedTrackColor = w.accent))
    }
}
