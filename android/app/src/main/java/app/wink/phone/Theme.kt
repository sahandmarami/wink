package app.wink.phone

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp

val Vazir = FontFamily(
    Font(R.font.vazirmatn_regular, FontWeight.Normal),
    Font(R.font.vazirmatn_medium, FontWeight.Medium),
    Font(R.font.vazirmatn_bold, FontWeight.Bold),
)

/** One colour theme: an accent; every other colour is derived from it, for dark and light mode. */
data class Pal(val name: String, val accent: Color)

val PALS = listOf(
    Pal("آبی", Color(0xFF3390EC)),
    Pal("بنفش وینک", Color(0xFF8B5CF6)),
    Pal("سبز", Color(0xFF22B573)),
    Pal("نارنجی", Color(0xFFF08A24)),
    Pal("صورتی", Color(0xFFE84393)),
    Pal("فیروزه‌ای", Color(0xFF14B8A6)),
    Pal("قرمز", Color(0xFFE5484D)),
    Pal("خاکستری", Color(0xFF8394A8)),
)

class WinkColors(
    val dark: Boolean,
    val accent: Color,
    val bg: Color,        // chat background (behind the wallpaper)
    val bar: Color,       // top / bottom bars, sheets
    val card: Color,      // cards, list rows
    val mine: Color,      // my bubbles
    val onMine: Color,
    val theirs: Color,    // the PC's bubbles
    val text: Color,
    val dim: Color,
    val wall1: Color,
    val wall2: Color,
    val good: Color,
    val bad: Color,
    val chip: Color,
)

fun colorsFor(pal: Int, dark: Boolean): WinkColors {
    val a = PALS.getOrElse(pal) { PALS[1] }.accent
    return if (dark) WinkColors(
        dark = true, accent = a,
        bg = lerp(Color(0xFF0D1117), a, 0.05f),
        bar = lerp(Color(0xFF161B22), a, 0.07f),
        card = lerp(Color(0xFF1B2129), a, 0.06f),
        mine = lerp(Color(0xFF15181D), a, 0.62f),
        onMine = Color.White,
        theirs = lerp(Color(0xFF1E242C), a, 0.06f),
        text = Color(0xFFF2F4F7),
        dim = Color(0xFF8B97A6),
        wall1 = lerp(Color(0xFF0B0F14), a, 0.10f),
        wall2 = lerp(Color(0xFF0B0F14), a, 0.02f),
        good = Color(0xFF6EE7A1), bad = Color(0xFFFF6B6B),
        chip = Color(0x55000000),
    ) else WinkColors(
        dark = false, accent = a,
        bg = lerp(Color(0xFFF4F6F9), a, 0.05f),
        bar = Color.White,
        card = Color.White,
        mine = lerp(Color.White, a, 0.22f),
        onMine = Color(0xFF0F172A),
        theirs = Color.White,
        text = Color(0xFF0F172A),
        dim = Color(0xFF64748B),
        wall1 = lerp(Color(0xFFEFF3F7), a, 0.18f),
        wall2 = lerp(Color(0xFFF7F9FB), a, 0.06f),
        good = Color(0xFF16A34A), bad = Color(0xFFDC2626),
        chip = Color(0x33000000),
    )
}

/** Live look settings: changing them in Settings recolours the app at once. */
object Look {
    var pal by mutableIntStateOf(1)
    var mode by mutableStateOf("system")
    var wallpaper by mutableStateOf(true)
    fun load() { pal = Engine.prefs.palette; mode = Engine.prefs.mode; wallpaper = Engine.prefs.wallpaper }
    fun setPalette(i: Int) { pal = i; Engine.prefs.palette = i }
    fun pickMode(m: String) { mode = m; Engine.prefs.mode = m }
    fun setWall(on: Boolean) { wallpaper = on; Engine.prefs.wallpaper = on }
}

val LocalW = staticCompositionLocalOf { colorsFor(1, true) }

@Composable
fun WinkTheme(content: @Composable () -> Unit) {
    val dark = when (Look.mode) { "dark" -> true; "light" -> false; else -> isSystemInDarkTheme() }
    val w = colorsFor(Look.pal, dark)
    val base = Typography()
    fun TextStyle.v() = copy(fontFamily = Vazir)
    val type = Typography(
        displayLarge = base.displayLarge.v(), displayMedium = base.displayMedium.v(), displaySmall = base.displaySmall.v(),
        headlineLarge = base.headlineLarge.v(), headlineMedium = base.headlineMedium.v(), headlineSmall = base.headlineSmall.v(),
        titleLarge = base.titleLarge.v(), titleMedium = base.titleMedium.v(), titleSmall = base.titleSmall.v(),
        bodyLarge = base.bodyLarge.v(), bodyMedium = base.bodyMedium.v(), bodySmall = base.bodySmall.v(),
        labelLarge = base.labelLarge.v(), labelMedium = base.labelMedium.v(), labelSmall = base.labelSmall.v(),
    )
    val scheme = if (dark) darkColorScheme(primary = w.accent, onPrimary = Color.White, background = w.bg, surface = w.bar, onSurface = w.text, onBackground = w.text, surfaceVariant = w.card, secondaryContainer = w.accent.copy(alpha = .25f))
    else lightColorScheme(primary = w.accent, onPrimary = Color.White, background = w.bg, surface = w.bar, onSurface = w.text, onBackground = w.text, surfaceVariant = w.card, secondaryContainer = w.accent.copy(alpha = .18f))
    MaterialTheme(colorScheme = scheme, typography = type) {
        CompositionLocalProvider(LocalW provides w, LocalLayoutDirection provides LayoutDirection.Rtl) { content() }
    }
}

/**
 * A chat bubble with a small tail at the bottom corner on the sender's side (Telegram style).
 * `mine` bubbles sit at the start (right in RTL), the PC's at the end.
 */
class BubbleShape(private val mine: Boolean, private val tail: Boolean) : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline {
        val r = with(density) { 17.dp.toPx() }
        val small = with(density) { 5.dp.toPx() }
        val t = with(density) { 7.dp.toPx() }
        val right = (mine && layoutDirection == LayoutDirection.Rtl) || (!mine && layoutDirection == LayoutDirection.Ltr)
        val p = Path()
        if (!tail) {
            p.addRoundRect(RoundRect(t.takeIf { !right } ?: 0f, 0f, size.width - (if (right) t else 0f), size.height, CornerRadius(r)))
            return Outline.Generic(p)
        }
        if (right) {
            val w = size.width - t
            p.addRoundRect(RoundRect(0f, 0f, w, size.height, topLeftCornerRadius = CornerRadius(r), topRightCornerRadius = CornerRadius(r), bottomRightCornerRadius = CornerRadius(small), bottomLeftCornerRadius = CornerRadius(r)))
            val tp = Path().apply {
                moveTo(w - 1f, size.height - r)
                quadraticBezierTo(w, size.height - small * 0.4f, size.width, size.height)
                lineTo(w - small, size.height)
                close()
            }
            p.addPath(tp)
        } else {
            p.addRoundRect(RoundRect(t, 0f, size.width, size.height, topLeftCornerRadius = CornerRadius(r), topRightCornerRadius = CornerRadius(r), bottomRightCornerRadius = CornerRadius(r), bottomLeftCornerRadius = CornerRadius(small)))
            val tp = Path().apply {
                moveTo(t + 1f, size.height - r)
                quadraticBezierTo(t, size.height - small * 0.4f, 0f, size.height)
                lineTo(t + small, size.height)
                close()
            }
            p.addPath(tp)
        }
        return Outline.Generic(p)
    }
}
