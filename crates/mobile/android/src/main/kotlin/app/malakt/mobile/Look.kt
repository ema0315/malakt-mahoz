package app.malakt.mobile

import android.content.res.AssetManager
import android.graphics.BitmapFactory
import android.graphics.Paint
import android.graphics.Typeface
import android.util.Base64
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import java.io.File
import kotlin.math.roundToInt
import org.json.JSONArray
import org.json.JSONObject

fun hex(text: String): Color {
    val digits = text.removePrefix("#")
    val value = digits.take(6).toLong(16)
    val alpha = if (digits.length == 8) digits.takeLast(2).toLong(16) else 0xff
    return Color((alpha shl 24) or value)
}

class Palette(private val tokens: JSONObject, val dark: Boolean) {
    private fun of(key: String) = if (tokens.has(key)) hex(tokens.getString(key)) else Color.Magenta

    val background = of("background")
    val foreground = of("foreground")
    val border = of("border")
    val input = of("input.border")
    val ring = of("ring")
    val selection = of("selection.background")
    val primary = of("primary.background")
    val primaryText = of("primary.foreground")
    val primaryPressed = of("primary.active.background")
    val secondary = of("secondary.background")
    val secondaryText = of("secondary.foreground")
    val secondaryHover = of("secondary.hover.background")
    val pressed = of("button.active.background")
    val muted = of("muted.background")
    val mutedText = of("muted.foreground")
    val accent = of("accent.background")
    val accentText = of("accent.foreground")
    val danger = of("danger.background")
    val dangerText = of("danger.foreground")
    val dangerPressed = of("danger.active.background")
    val success = of("success.background")
    val successText = of("success.foreground")
    val successPressed = of("button.success.active.background")
    val warning = of("warning.background")
    val warningText = of("warning.foreground")
    val info = of("info.background")
    val infoText = of("info.foreground")
    val link = of("link.foreground")
    val popover = of("popover.background")
    val popoverText = of("popover.foreground")
    val sidebar = of("sidebar.background")
    val sidebarBorder = of("sidebar.border")
    val sidebarAccent = of("sidebar.accent.background")
    val listHover = of("list.hover.background")
    val listActive = of("list.active.background")
    val rowBorder = of("table.row.border")
    val switch = of("switch.background")
    val thumb = of("scrollbar.thumb.background")
    val overlay = of("overlay")
    val field = if (dark) input.copy(alpha = input.alpha * .3f) else background
    val high = hex("#b04e1c")
    val medium = hex("#80660d")

    fun tone(name: String) = when (name) {
        "muted" -> mutedText
        "primary" -> primary
        "info" -> info
        "success" -> success
        "danger" -> danger
        "high" -> high
        "medium" -> medium
        else -> foreground
    }
}

fun tint(text: String, fallback: Color) = if (text.isEmpty()) fallback else hex(text)

object Look {
    var data by mutableStateOf(JSONObject())
        private set
    var dark by mutableStateOf(false)
    var system by mutableFloatStateOf(1f)
    var path = ""
    var still = false
    private var light by mutableStateOf<Palette?>(null)
    private var night by mutableStateOf<Palette?>(null)
    var stock by mutableStateOf<FontFamily>(FontFamily.Default)
        private set
    var stockMono by mutableStateOf<FontFamily>(FontFamily.Monospace)
        private set

    val ready get() = light != null
    val colors: Palette get() = checkNotNull(if (dark) night else light)
    val rem get() = 17.6f * data.optInt("zoom", 100) / 100f * system
    val family get() = chosen("font", stock)
    val mono get() = chosen("mono", stockMono)
    val floating get() = data.optBoolean("floating")
    val cards get() = data.optBoolean("cards")
    val scene get() = data.text("scene")
    val feel get() = data.text("feel")
    val rows get() = data.optDouble("rows", 1.0).toFloat()
    val cardRows get() = data.optDouble("cardRows", 1.0).toFloat()

    private fun chosen(key: String, usual: FontFamily): FontFamily = when (val name = data.text(key)) {
        "" -> usual
        "system" -> FontFamily.Default
        else -> Fonts.family(name) ?: usual
    }

    fun read(next: JSONObject) {
        if (next.toString() == data.toString()) return
        light = Palette(next.getJSONObject("light"), false)
        night = Palette(next.getJSONObject("dark"), true)
        data = next
    }

    fun load(assets: AssetManager) {
        stock = FontFamily(
            Font("LINESeedJP-Regular.ttf", assets, FontWeight.Normal),
            Font("LINESeedJP-Bold.ttf", assets, FontWeight.Bold),
        )
        stockMono = FontFamily(Font("JetBrainsMonoNerdFontMono-Regular.ttf", assets))
    }
}

object Fonts {
    private val files by lazy {
        File("/system/fonts").listFiles().orEmpty().filter { it.extension.lowercase() in setOf("ttf", "otf", "ttc") }
            .associateBy { it.nameWithoutExtension.removeSuffix("-Regular") }.filterKeys { '-' !in it }.toSortedMap(String.CASE_INSENSITIVE_ORDER)
    }
    private val faces = HashMap<String, Typeface?>()

    val names get() = files.keys.toList()

    private fun face(name: String) = faces.getOrPut(name) { files[name]?.let { runCatching { Typeface.createFromFile(it) }.getOrNull() } }

    fun even(name: String): Boolean {
        val paint = Paint().apply { typeface = face(name) ?: return false }
        return listOf("i", "W", "0").map(paint::measureText).distinct().size == 1
    }

    fun family(name: String): FontFamily? = face(name)?.let { FontFamily(it) }
}

val C: Palette get() = Look.colors
fun rem(value: Number): Dp = (value.toFloat() * Look.rem).dp
fun s(steps: Number): Dp = rem(steps.toFloat() / 4f)
fun u(value: Number): Dp = (value.toFloat() * 1.25f).dp

object Size {
    const val XS = .75f
    const val SM = .875f
    const val BASE = 1f
    const val LG = 1.125f
    const val XL = 1.25f
}

object Round {
    val md: Dp get() = if (Look.floating) 12.dp else rem(.375f)
    val lg: Dp get() = if (Look.floating) 14.dp else rem(.5f)
}

val LocalInk = compositionLocalOf { Color.Unspecified }
val LocalHalo = compositionLocalOf<Shadow?> { null }

@Composable
fun halo(color: Color, width: Double, blur: Double): Shadow =
    Shadow(color, Offset.Zero, with(LocalDensity.current) { (width * 2 + blur).toFloat().dp.toPx() }.coerceAtLeast(.1f))

@Composable
fun Ink(color: Color, content: @Composable () -> Unit) =
    CompositionLocalProvider(LocalInk provides color, content = content)

@Composable
fun ink(): Color = LocalInk.current.takeIf { it != Color.Unspecified } ?: C.foreground

private class Outline(val path: Path, val fill: Boolean, val stroke: Float)
private class Drawing(val box: Float, val outlines: List<Outline>, val image: ImageBitmap?)

object Art {
    private val drawings = HashMap<String, Drawing>()

    private fun path(text: String) = Path().apply {
        fillType = PathFillType.NonZero
        val parts = text.split(' ')
        var at = 0
        fun next() = parts[++at].toFloat()
        while (at < parts.size) {
            when (parts[at]) {
                "M" -> moveTo(next(), next())
                "L" -> lineTo(next(), next())
                "Q" -> quadraticTo(next(), next(), next(), next())
                "C" -> cubicTo(next(), next(), next(), next(), next(), next())
                "Z" -> close()
            }
            at++
        }
    }

    private fun drawing(row: JSONObject): Drawing {
        val image = row.text("image").takeIf { it.isNotEmpty() }?.let {
            val bytes = Base64.decode(it, Base64.DEFAULT)
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size).asImageBitmap()
        }
        val outlines = row.rows("outlines").map {
            Outline(path(it.text("path")), it.optBoolean("fill"), it.optDouble("stroke", 0.0).toFloat())
        }
        return Drawing(row.optDouble("box", 24.0).toFloat(), outlines, image)
    }

    fun load(names: Collection<String>) {
        val missing = names.filter { it !in drawings }
        if (missing.isEmpty()) return
        val request = screen("draw").put("names", JSONArray(missing))
        val found = JSONObject(Main.call(Look.path, request.toString()))
        for (name in missing) drawings[name] = drawing(found.getJSONObject(name))
    }

    fun forget() = drawings.keys.removeAll { it.startsWith("custom") }

    @Composable
    fun Show(name: String, size: Dp, tint: Color, modifier: Modifier, round: Boolean) {
        val art = remember(name) { load(listOf(name)); drawings.getValue(name) }
        if (art.image != null) {
            val shaped = if (round) modifier.size(size).clip(CircleShape) else modifier.size(size)
            Image(art.image, null, shaped, contentScale = if (round) ContentScale.Crop else ContentScale.Fit)
            return
        }
        Canvas(modifier.size(size)) { lines(art, this.size.minDimension, tint) }
    }

    private fun DrawScope.lines(art: Drawing, size: Float, tint: Color) = scale(size / art.box, size / art.box, Offset.Zero) {
        for (line in art.outlines) {
            if (line.fill) drawPath(line.path, tint, style = Fill)
            if (line.stroke > 0f) {
                drawPath(line.path, tint, style = Stroke(line.stroke, cap = StrokeCap.Round, join = StrokeJoin.Round))
            }
        }
    }

    fun DrawScope.stamp(name: String, size: Float, tint: Color) {
        val art = drawings[name] ?: return
        if (art.image == null) lines(art, size, tint)
        else drawImage(art.image, dstSize = IntSize(size.roundToInt(), size.roundToInt()), alpha = tint.alpha)
    }
}

@Composable
fun Icon(name: String, modifier: Modifier = Modifier, size: Dp = rem(1), tint: Color = ink(), round: Boolean = false) =
    Art.Show(name, size, tint, modifier, round)
