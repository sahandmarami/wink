package app.wink.phone

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.AsyncImage
import com.google.zxing.BarcodeFormat
import com.journeyapps.barcodescanner.BarcodeEncoder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The share section, laid out like Xender / SHAREit: two big buttons (Send / Receive), a picker with
 * tabs for apps, photos, videos and files, a QR to connect the two phones, and a transfer list.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ShareTab(a: Actions) {
    val w = LocalW.current
    val ctx = LocalContext.current
    val phase by Share.phase.collectAsState()
    var screen by rememberSaveable { mutableStateOf("home") } // home | pick | receive | transfer
    // the transfer screen takes over while something is moving
    LaunchedEffect(phase) {
        if (phase == "connecting" || phase == "sending") screen = "transfer"
    }
    Column(Modifier.fillMaxSize()) {
        TopAppBar(
            colors = TopAppBarDefaults.topAppBarColors(containerColor = w.bar, titleContentColor = w.text),
            navigationIcon = {
                if (screen != "home") IconButton(onClick = {
                    if (screen == "receive" || screen == "transfer") Share.reset(ctx)
                    screen = "home"
                }) { Icon(Icons.Filled.ArrowForward, "برگشت", tint = w.text) }
            },
            title = {
                Text(when (screen) { "pick" -> "انتخاب برای ارسال"; "receive" -> "دریافت"; "transfer" -> "انتقال"; else -> "اشتراک با گوشی دیگر" }, fontWeight = FontWeight.Bold)
            },
        )
        when (screen) {
            "pick" -> Picker(a) { a.scanShare() }
            "receive" -> Receive(a)
            "transfer" -> Transfer(receiving = false) { Share.reset(ctx); screen = "home" }
            else -> ShareHome(
                send = { screen = "pick" },
                receive = {
                    a.askPerms(Share.neededPermissions()) { ok ->
                        Share.startReceive(ctx, ok)
                        screen = "receive"
                    }
                },
            )
        }
    }
}

@Composable
private fun ShareHome(send: () -> Unit, receive: () -> Unit) {
    val w = LocalW.current
    Column(Modifier.fillMaxSize().padding(22.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Spacer(Modifier.height(18.dp))
        Text("بدون اینترنت، با سرعت وای‌فای", color = w.text, fontSize = 20.sp, fontWeight = FontWeight.Bold)
        Spacer(Modifier.height(6.dp))
        Text("برنامه‌ها، عکس‌ها، ویدیوها و فایل‌ها را مستقیم به گوشیِ کنار دستت بفرست. روی گوشیِ دیگر هم وینک باید نصب باشد.", color = w.dim, textAlign = TextAlign.Center, fontSize = 14.sp)
        Spacer(Modifier.height(34.dp))
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
            BigRound("ارسال", Icons.Filled.Upload, listOf(w.accent, w.accent.copy(alpha = .65f)), send)
            BigRound("دریافت", Icons.Filled.Download, listOf(Color(0xFF22B573), Color(0xFF14B8A6)), receive)
        }
        Spacer(Modifier.height(34.dp))
        Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(18.dp)).background(w.card).padding(16.dp)) {
            Tip(Icons.Filled.Apps, "برنامه‌ها کامل می‌روند (همه‌ی تکه‌های APK با هم) و طرف مقابل با یک «نصب» نصبشان می‌کند. اطلاعات داخل برنامه منتقل نمی‌شود.")
            Spacer(Modifier.height(10.dp))
            Tip(Icons.Filled.QrCode2, "گیرنده «دریافت» را می‌زند و کد را نشان می‌دهد؛ فرستنده بعد از انتخاب، کد را اسکن می‌کند.")
            Spacer(Modifier.height(10.dp))
            Tip(Icons.Filled.Wifi, "اگر هر دو روی یک وای‌فای باشید مستقیم وصل می‌شود، وگرنه گیرنده یک هات‌اسپات موقت می‌سازد.")
        }
    }
}

@Composable
private fun Tip(icon: ImageVector, t: String) {
    val w = LocalW.current
    Row(verticalAlignment = Alignment.Top) {
        Icon(icon, null, tint = w.accent, modifier = Modifier.size(20.dp))
        Spacer(Modifier.width(10.dp))
        Text(t, color = w.text, fontSize = 13.sp, lineHeight = 20.sp)
    }
}

@Composable
private fun BigRound(label: String, icon: ImageVector, colors: List<Color>, onClick: () -> Unit) {
    val w = LocalW.current
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.size(124.dp).clip(CircleShape).background(Brush.linearGradient(colors)).clickable(onClick = onClick), contentAlignment = Alignment.Center) {
            Icon(icon, null, tint = Color.White, modifier = Modifier.size(52.dp))
        }
        Spacer(Modifier.height(10.dp))
        Text(label, color = w.text, fontSize = 17.sp, fontWeight = FontWeight.Bold)
    }
}

// ------------------------------------------------------------------ picker
@Composable
private fun Picker(a: Actions, go: () -> Unit) {
    val w = LocalW.current
    val ctx = LocalContext.current
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val sel by Share.selected.collectAsState()
    Column(Modifier.fillMaxSize()) {
        val tabs = listOf("برنامه‌ها" to Icons.Filled.Apps, "عکس‌ها" to Icons.Filled.Image, "ویدیوها" to Icons.Filled.Movie, "فایل‌ها" to Icons.AutoMirrored.Filled.InsertDriveFile)
        TabRow(selectedTabIndex = tab, containerColor = w.bar, contentColor = w.accent) {
            tabs.forEachIndexed { i, (t, ic) ->
                Tab(selected = tab == i, onClick = { tab = i }, text = { Text(t, fontSize = 12.sp, maxLines = 1) }, icon = { Icon(ic, null) }, selectedContentColor = w.accent, unselectedContentColor = w.dim)
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when (tab) {
                0 -> AppsGrid()
                1 -> MediaGrid(a, video = false)
                2 -> MediaGrid(a, video = true)
                else -> FilesList(a)
            }
        }
        // the selection bar
        Row(Modifier.fillMaxWidth().background(w.bar).padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(if (sel.isEmpty()) "چیزی انتخاب نشده" else "${sel.size} مورد", color = w.text, fontWeight = FontWeight.Bold)
                if (sel.isNotEmpty()) Text(sizeText(sel.sumOf { it.size }), color = w.dim, fontSize = 12.sp)
            }
            if (sel.isNotEmpty()) TextButton(onClick = { Share.clearSelection() }) { Text("پاک کردن", color = w.dim) }
            Button(onClick = go, enabled = sel.isNotEmpty(), shape = RoundedCornerShape(14.dp), colors = ButtonDefaults.buttonColors(containerColor = w.accent, contentColor = Color.White)) {
                Icon(Icons.Filled.QrCodeScanner, null); Spacer(Modifier.width(6.dp)); Text("ارسال")
            }
        }
    }
}

@Composable
private fun Check(on: Boolean, modifier: Modifier = Modifier) {
    val w = LocalW.current
    Box(modifier.size(24.dp).clip(CircleShape).background(if (on) w.accent else Color(0x66000000)).border(2.dp, Color.White, CircleShape), contentAlignment = Alignment.Center) {
        if (on) Icon(Icons.Filled.Check, null, tint = Color.White, modifier = Modifier.size(15.dp))
    }
}

@Composable
private fun AppsGrid() {
    val w = LocalW.current
    val ctx = LocalContext.current
    var apps by remember { mutableStateOf<List<Share.AppInfo>?>(null) }
    val sel by Share.selected.collectAsState()
    LaunchedEffect(Unit) { apps = withContext(Dispatchers.IO) { Share.loadApps(ctx) } }
    val list = apps
    if (list == null) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = w.accent) }; return }
    if (list.isEmpty()) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text("برنامه‌ای پیدا نشد", color = w.dim) }; return }
    LazyVerticalGrid(GridCells.Adaptive(84.dp), Modifier.fillMaxSize(), contentPadding = PaddingValues(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        items(list, key = { it.pkg }) { app ->
            val on = sel.any { it.id == "app:" + app.pkg }
            Column(
                Modifier.clip(RoundedCornerShape(14.dp)).background(if (on) w.accent.copy(alpha = .16f) else Color.Transparent)
                    .clickable { Share.toggle(Share.appItem(app)) }.padding(6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Box {
                    val icon: Bitmap? = app.icon
                    if (icon != null) Image(icon.asImageBitmap(), null, Modifier.size(54.dp))
                    else Box(Modifier.size(54.dp).clip(RoundedCornerShape(14.dp)).background(w.card))
                    Check(on, Modifier.align(Alignment.TopStart).offset(x = (-4).dp, y = (-4).dp))
                }
                Spacer(Modifier.height(4.dp))
                Text(app.label, color = w.text, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
                Text(sizeText(app.size) + if (app.files.size > 1) " · ${app.files.size} تکه" else "", color = w.dim, fontSize = 10.sp, maxLines = 1)
            }
        }
    }
}

@Composable
private fun MediaGrid(a: Actions, video: Boolean) {
    val w = LocalW.current
    val ctx = LocalContext.current
    var granted by remember { mutableStateOf(Share.hasMedia(ctx, video)) }
    var media by remember(video, granted) { mutableStateOf<List<Share.Media>?>(null) }
    val sel by Share.selected.collectAsState()
    if (!granted) {
        Column(Modifier.fillMaxSize().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
            Icon(if (video) Icons.Filled.Movie else Icons.Filled.Image, null, tint = w.accent, modifier = Modifier.size(54.dp))
            Spacer(Modifier.height(10.dp))
            Text("برای نشان دادن ${if (video) "ویدیوها" else "عکس‌ها"} اجازه لازم است", color = w.text, textAlign = TextAlign.Center)
            Spacer(Modifier.height(12.dp))
            Button(onClick = { a.askPerms(Share.mediaPermissions(video)) { granted = Share.hasMedia(ctx, video) } }, colors = ButtonDefaults.buttonColors(containerColor = w.accent, contentColor = Color.White)) { Text("اجازه بده") }
        }
        return
    }
    LaunchedEffect(video, granted) { media = withContext(Dispatchers.IO) { Share.loadMedia(ctx, video) } }
    val list = media
    if (list == null) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = w.accent) }; return }
    if (list.isEmpty()) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text("چیزی پیدا نشد", color = w.dim) }; return }
    LazyVerticalGrid(GridCells.Adaptive(110.dp), Modifier.fillMaxSize(), contentPadding = PaddingValues(2.dp), verticalArrangement = Arrangement.spacedBy(2.dp), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        items(list, key = { it.uri.toString() }) { m ->
            val on = sel.any { it.id == "m:" + m.uri }
            Box(Modifier.aspectRatio(1f).clickable { Share.toggle(Share.mediaItem(m)) }) {
                AsyncImage(model = m.uri, contentDescription = m.name, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                if (on) Box(Modifier.fillMaxSize().background(w.accent.copy(alpha = .28f)))
                if (video) Icon(Icons.Filled.PlayCircle, null, tint = Color.White, modifier = Modifier.align(Alignment.Center).size(30.dp))
                Check(on, Modifier.align(Alignment.TopStart).padding(6.dp))
                Text(sizeText(m.size), color = Color.White, fontSize = 10.sp, modifier = Modifier.align(Alignment.BottomEnd).background(Color(0x88000000)).padding(horizontal = 4.dp))
            }
        }
    }
}

@Composable
private fun FilesList(a: Actions) {
    val w = LocalW.current
    val sel by Share.selected.collectAsState()
    val files = sel.filter { it.kind == "file" }
    Column(Modifier.fillMaxSize().padding(14.dp)) {
        Button(onClick = a.pickShareFiles, modifier = Modifier.fillMaxWidth().height(52.dp), shape = RoundedCornerShape(14.dp), colors = ButtonDefaults.buttonColors(containerColor = w.card, contentColor = w.text)) {
            Icon(Icons.Filled.FolderOpen, null, tint = w.accent); Spacer(Modifier.width(8.dp)); Text("انتخاب فایل از حافظه")
        }
        Spacer(Modifier.height(12.dp))
        LazyColumn(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            items(files, key = { it.id }) { f ->
                Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(w.card).padding(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.AutoMirrored.Filled.InsertDriveFile, null, tint = w.accent)
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text(f.label, color = w.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(sizeText(f.size), color = w.dim, fontSize = 12.sp)
                    }
                    IconButton(onClick = { Share.toggle(f) }) { Icon(Icons.Filled.Close, "حذف", tint = w.dim) }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ receive: the QR + what arrives
@Composable
private fun Receive(a: Actions) {
    val w = LocalW.current
    val ctx = LocalContext.current
    val qr by Share.qr.collectAsState()
    val msg by Share.message.collectAsState()
    val phase by Share.phase.collectAsState()
    val xs by Share.xfers.collectAsState()
    val bmp = remember(qr) { qr?.let { try { BarcodeEncoder().encodeBitmap(it, BarcodeFormat.QR_CODE, 640, 640) } catch (e: Exception) { null } } }
    DisposableEffect(Unit) { onDispose { if (Share.busy.value == 0) Share.stop(ctx) } }
    if (xs.isNotEmpty()) { Transfer(receiving = true) { Share.reset(ctx); Share.startReceive(ctx, Share.hasPermissions(ctx)) }; return }
    Column(Modifier.fillMaxSize().padding(22.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Spacer(Modifier.height(8.dp))
        Box(Modifier.size(270.dp).clip(RoundedCornerShape(22.dp)).background(Color.White).padding(14.dp), contentAlignment = Alignment.Center) {
            if (bmp != null) Image(bmp.asImageBitmap(), "QR", Modifier.fillMaxSize()) else CircularProgressIndicator(color = w.accent)
        }
        Spacer(Modifier.height(16.dp))
        Text(msg.ifEmpty { "در حال آماده‌سازی…" }, color = if (phase == "failed") w.bad else w.text, textAlign = TextAlign.Center)
        Spacer(Modifier.height(8.dp))
        Text("روی گوشیِ فرستنده: وینک ← اشتراک ← ارسال ← انتخاب ← اسکن همین کد", color = w.dim, fontSize = 13.sp, textAlign = TextAlign.Center)
        Spacer(Modifier.height(16.dp))
        if (!Installer.canInstall(ctx)) {
            OutlinedButton(onClick = { Installer.askPermission(ctx) }, shape = RoundedCornerShape(12.dp)) { Text("اجازه‌ی نصب برنامه‌ها را از حالا بده", color = w.accent) }
        }
    }
}

// ------------------------------------------------------------------ the transfer list (both sides)
@Composable
private fun Transfer(receiving: Boolean, again: () -> Unit) {
    val w = LocalW.current
    val ctx = LocalContext.current
    val xs by Share.xfers.collectAsState()
    val phase by Share.phase.collectAsState()
    val msg by Share.message.collectAsState()
    val speed by Share.speed.collectAsState()
    val peer by Share.peer.collectAsState()
    val total = xs.sumOf { it.size }.coerceAtLeast(1)
    val done = xs.sumOf { it.done }
    Column(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxWidth().background(w.bar).padding(16.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(44.dp).clip(CircleShape).background(w.accent.copy(alpha = .18f)), contentAlignment = Alignment.Center) {
                    Icon(if (receiving) Icons.Filled.Download else Icons.Filled.Upload, null, tint = w.accent)
                }
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(peer.ifEmpty { if (receiving) "گیرنده" else "گوشیِ مقابل" }, color = w.text, fontWeight = FontWeight.Bold)
                    Text(msg, color = if (phase == "failed") w.bad else w.dim, fontSize = 12.sp, maxLines = 2)
                }
                if (speed > 0) Text(sizeText(speed) + "/s", color = w.accent, fontWeight = FontWeight.Bold)
            }
            Spacer(Modifier.height(10.dp))
            LinearProgressIndicator(progress = { (done.toFloat() / total).coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)), color = w.accent, trackColor = w.accent.copy(alpha = .15f))
            Text("${sizeText(done)} از ${sizeText(total)}", color = w.dim, fontSize = 12.sp, modifier = Modifier.padding(top = 4.dp))
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(xs, key = { it.id }) { x ->
                Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(w.card).padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(42.dp).clip(RoundedCornerShape(12.dp)).background(w.accent.copy(alpha = .14f)), contentAlignment = Alignment.Center) {
                        Icon(when (x.kind) { "app" -> Icons.Filled.Android; "photo" -> Icons.Filled.Image; "video" -> Icons.Filled.Movie; else -> Icons.AutoMirrored.Filled.InsertDriveFile }, null, tint = w.accent)
                    }
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text(x.label, color = w.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        val st = when (x.state) {
                            "wait" -> "در صف"; "go" -> "${sizeText(x.done)} / ${sizeText(x.size)}"; "done" -> if (x.kind == "app" && receiving) (if (x.why.isNotEmpty()) x.why else "رسید — آماده‌ی نصب") else "تمام شد ✓"
                            "installing" -> "در حال نصب…"; "installed" -> "نصب شد ✓"; "failed" -> "ناموفق"; else -> ""
                        }
                        Text(st, color = if (x.state == "failed") w.bad else w.dim, fontSize = 12.sp)
                        if (x.state == "go") LinearProgressIndicator(progress = { (x.done.toFloat() / x.size.coerceAtLeast(1)).coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth().padding(top = 5.dp).height(3.dp), color = w.accent, trackColor = w.accent.copy(alpha = .15f))
                    }
                    if (receiving && x.kind == "app" && x.state == "done") {
                        Button(onClick = { Share.installReceived(ctx, x.id) }, shape = RoundedCornerShape(10.dp), colors = ButtonDefaults.buttonColors(containerColor = w.accent, contentColor = Color.White), contentPadding = PaddingValues(horizontal = 12.dp)) { Text("نصب") }
                    }
                    if (x.state == "done" && x.kind != "app") Icon(Icons.Filled.CheckCircle, null, tint = w.good)
                    if (x.state == "installed") Icon(Icons.Filled.CheckCircle, null, tint = w.good)
                }
            }
        }
        if (phase == "done" || phase == "failed") {
            Row(Modifier.fillMaxWidth().background(w.bar).padding(12.dp), horizontalArrangement = Arrangement.Center) {
                Button(onClick = again, shape = RoundedCornerShape(14.dp), colors = ButtonDefaults.buttonColors(containerColor = w.accent, contentColor = Color.White)) {
                    Text(if (receiving) "دریافت دوباره" else "تمام")
                }
            }
        }
    }
}
