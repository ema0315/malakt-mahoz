package app.malakt.mobile

import android.animation.ValueAnimator
import android.app.UiModeManager
import android.content.Context
import android.content.res.AssetManager
import android.graphics.BitmapFactory
import android.graphics.Typeface
import android.graphics.fonts.Font as DeviceFont
import android.graphics.fonts.FontFamily as DeviceFamily
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Base64
import androidx.annotation.RequiresApi
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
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
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.AndroidFont
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontLoadingStrategy
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import kotlin.math.pow
import kotlin.math.roundToInt
import org.json.JSONArray
import org.json.JSONObject

fun hex(text: String): Color {
    val digits = text.removePrefix("#")
    val value = digits.take(6).toLong(16)
    val alpha = if (digits.length == 8) digits.takeLast(2).toLong(16) else 0xff
    return Color((alpha shl 24) or value)
}

class Palette(private val tokens: JSONObject, val dark: Boolean, contrast: Float = 0f) {
    private val strength = contrast.coerceIn(0f, 1f)
    private fun of(key: String) = if (tokens.has(key)) hex(tokens.getString(key)) else Color.Magenta
    private fun strong(key: String, part: Float) = if (strength == 0f) of(key) else lerp(of(key), of("foreground"), part * strength)

    val background = of("background")
    val foreground = of("foreground")
    val border = strong("border", .45f)
    val input = strong("input.border", .45f)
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
    val mutedText = strong("muted.foreground", .5f)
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
    val sidebarBorder = strong("sidebar.border", .45f)
    val sidebarAccent = of("sidebar.accent.background")
    val listHover = of("list.hover.background")
    val listActive = of("list.active.background")
    val rowBorder = strong("table.row.border", .45f)
    val switch = strong("switch.background", .45f)
    val thumb = of("scrollbar.thumb.background")
    val overlay = of("overlay")
    val field = if (dark) input.copy(alpha = input.alpha * .3f) else background
    val faint = mutedText.copy(alpha = mutedText.alpha * (.5f + .3f * strength))
    val high = hex("#b04e1c")
    val medium = hex("#80660d")

    fun tone(name: String) = when (name) {
        "muted" -> mutedText
        "primary" -> primary
        "info" -> info
        "success" -> success
        "danger" -> danger
        "warning" -> warning
        "high" -> high
        "medium" -> medium
        else -> foreground
    }
}

fun tint(text: String, fallback: Color) = if (text.isEmpty()) fallback else hex(text)

object Look {
    const val ROOM = 1.3f
    private val marks = setOf("appIcon", "appTint", "homeIcon")
    var data by mutableStateOf(JSONObject())
        private set
    var mark by mutableStateOf(JSONObject())
        private set
    var dark by mutableStateOf(false)
    var system by mutableFloatStateOf(1f)
    var path = ""
    var still = false
        get() = field || calm
    private var calm by mutableStateOf(false)
    private var contrast by mutableFloatStateOf(0f)
    fun span(time: Int) = if (still) 0 else time
    private val light by derivedStateOf { data.optJSONObject("light")?.let { Palette(it, false, contrast) } }
    private val night by derivedStateOf { data.optJSONObject("dark")?.let { Palette(it, true, contrast) } }
    var stock by mutableStateOf<FontFamily>(FontFamily.Default)
        private set
    var stockMono by mutableStateOf<FontFamily>(FontFamily.Monospace)
        private set

    val ready get() = light != null
    val colors: Palette get() = checkNotNull(if (dark) night else light)
    val big get() = system > ROOM
    val rem get() = 17.6f * data.optInt("zoom", 100) / 100f * minOf(system, ROOM)
    fun letters(size: Float) = size * rem * maxOf(1f, system / ROOM).pow(minOf(1f, Size.SM / size))
    var grip by mutableFloatStateOf(Buttons.STANDARD / 100f)
    val family by derivedStateOf { Fonts.family(data.strings("fonts")) ?: if (Words.script == null) stock else FontFamily.Default }
    val mono by derivedStateOf { Fonts.family(data.strings("monos")) ?: stockMono }
    val floating get() = data.optBoolean("floating")
    val cards get() = data.optBoolean("cards")
    val beside get() = data.optBoolean("beside")
    val columns get() = data.optInt("columns")
    val scene get() = data.text("scene")
    val feel get() = data.text("feel")
    val rows get() = data.optDouble("rows", 1.0).toFloat()
    val cardRows get() = data.optDouble("cardRows", 1.0).toFloat()

    fun read(next: JSONObject) {
        val (marked, rest) = next.keys().asSequence().toList().partition(marks::contains)
        val nextMark = JSONObject(next, marked.toTypedArray())
        if (nextMark.toString() != mark.toString()) mark = nextMark
        val nextData = JSONObject(next, rest.toTypedArray())
        if (nextData.toString() == data.toString()) return
        data = nextData
    }

    fun follow(context: Context): () -> Unit {
        val speed = if (Build.VERSION.SDK_INT >= 33) followSpeed() else readSpeed()
        val contrasts: () -> Unit = if (Build.VERSION.SDK_INT >= 34) followContrast(context) else ({})
        return {
            speed()
            contrasts()
        }
    }

    private fun readSpeed(): () -> Unit {
        calm = !ValueAnimator.areAnimatorsEnabled()
        return {}
    }

    @RequiresApi(33)
    private fun followSpeed(): () -> Unit {
        val speed = ValueAnimator.DurationScaleChangeListener { calm = it == 0f }
        calm = ValueAnimator.getDurationScale() == 0f
        ValueAnimator.registerDurationScaleChangeListener(speed)
        return { ValueAnimator.unregisterDurationScaleChangeListener(speed) }
    }

    @RequiresApi(34)
    private fun followContrast(context: Context): () -> Unit {
        val modes = context.getSystemService(UiModeManager::class.java)
        val contrasts = UiModeManager.ContrastChangeListener { contrast = it }
        contrast = modes.contrast
        modes.addContrastChangeListener(context.mainExecutor, contrasts)
        return { modes.removeContrastChangeListener(contrasts) }
    }

    fun load(assets: AssetManager) {
        Fonts.assets = assets
        stock = FontFamily(
            Font(SEED, assets, FontWeight.Normal),
            Font(SEED_BOLD, assets, FontWeight.Bold),
        )
        stockMono = FontFamily(Font(JETBRAINS, assets))
    }
}

private const val SEED_NAME = "LINE Seed JP"
private const val SEED = "LINESeedJP-Regular.ttf"
private const val SEED_BOLD = "LINESeedJP-Bold.ttf"
private const val JETBRAINS = "JetBrainsMonoNerdFontMono-Regular.ttf"

object Fonts {
    lateinit var assets: AssetManager
    private val carried = mapOf(SEED_NAME to listOf(SEED, SEED_BOLD), "JetBrainsMono Nerd Font Mono" to listOf(JETBRAINS))
    private val files by lazy {
        File("/system/fonts").listFiles().orEmpty().filter { it.extension.lowercase() in setOf("ttf", "otf", "ttc") }
            .associateBy { it.nameWithoutExtension.removeSuffix("-Regular") }.filterKeys { '-' !in it }
    }
    private val faces = HashMap<String, Typeface?>()
    private val families = HashMap<List<String>, FontFamily>()

    val names get() = listOf(SEED_NAME) + (carried.keys + files.keys - SEED_NAME).sortedWith(String.CASE_INSENSITIVE_ORDER)

    private fun face(name: String) = faces.getOrPut(name) {
        carried[name]?.let { Typeface.createFromAsset(assets, it.first()) }
            ?: files[name]?.let { runCatching { Typeface.createFromFile(it) }.getOrNull() }
    }

    fun has(name: String) = face(name) != null

    fun family(names: List<String>): FontFamily? {
        val found = names.filter(::has)
        val first = found.firstOrNull() ?: return null
        if (first in carried && (found.size == 1 || Build.VERSION.SDK_INT < 29)) return if (first == SEED_NAME) Look.stock else Look.stockMono
        return families.getOrPut(found) {
            val face = (if (Build.VERSION.SDK_INT >= 29) runCatching { joined(found) }.getOrNull() else null) ?: checkNotNull(face(first))
            FontFamily(Ready(face, FontWeight.Normal), Ready(heavy(face), FontWeight.Bold))
        }
    }

    private fun heavy(face: Typeface) = if (Build.VERSION.SDK_INT >= 28) Typeface.create(face, 700, false) else Typeface.create(face, Typeface.BOLD)

    @RequiresApi(29)
    private fun joined(names: List<String>): Typeface {
        val parts = names.map { name ->
            val fonts = carried[name]?.map { DeviceFont.Builder(assets, it).build() } ?: listOf(DeviceFont.Builder(files.getValue(name)).build())
            DeviceFamily.Builder(fonts.first()).apply { fonts.drop(1).forEach(::addFont) }.build()
        }
        return Typeface.CustomFallbackBuilder(parts.first()).apply { parts.drop(1).forEach(::addCustomFallback) }.build()
    }
}

private class Ready(val face: Typeface, override val weight: FontWeight) : AndroidFont(FontLoadingStrategy.Blocking, Loader, FontVariation.Settings()) {
    override val style get() = FontStyle.Normal
}

private object Loader : AndroidFont.TypefaceLoader {
    override fun loadBlocking(context: Context, font: AndroidFont) = (font as Ready).face
    override suspend fun awaitLoad(context: Context, font: AndroidFont) = (font as Ready).face
}

object Buttons {
    const val STANDARD = 120
    private const val KEY = "buttons"
    private val sizes = listOf(100, STANDARD, 140, 160)
    var chosen by mutableIntStateOf(STANDARD)
        private set
    val choices get() = sizes.zip(listOf(tr("小", "button-size"), tr("標準"), tr("大", "button-size"), tr("特大", "button-size"))) { size, name -> json("id" to "$size", "name" to name) }

    private fun kept(context: Context) = context.getSharedPreferences("profiles", 0)

    fun load(context: Context) {
        chosen = kept(context).getInt(KEY, STANDARD).takeIf { it in sizes } ?: STANDARD
        Look.grip = chosen / 100f
    }

    fun choose(context: Context, size: Int) {
        kept(context).edit().apply { if (size == STANDARD) remove(KEY) else putInt(KEY, size) }.apply()
        load(context)
    }
}

val TOUCH = 48.dp
val EDGE: Dp get() = s(1.5f)
fun grip(value: Dp): Dp = value * Look.grip
fun reach(value: Dp): Dp = maxOf(TOUCH, grip(value))

val C: Palette get() = Look.colors
fun rem(value: Number): Dp = (value.toFloat() * Look.rem).dp
fun letters(size: Number): Dp = Look.letters(size.toFloat()).dp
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

val LocalSnug = compositionLocalOf { false }
val LocalInk = compositionLocalOf { Color.Unspecified }
val LocalHalo = compositionLocalOf<Shadow?> { null }

@Composable
fun halo(color: Color, width: Double, blur: Double): Shadow =
    Shadow(color, Offset.Zero, with(LocalDensity.current) { (width * 2 + blur).toFloat().dp.toPx() }.coerceAtLeast(.1f))

@Composable
fun Snug(content: @Composable () -> Unit) = CompositionLocalProvider(LocalSnug provides true, content = content)

@Composable
fun grows(): Boolean = Look.big && !LocalSnug.current

@Composable
fun Ink(color: Color, content: @Composable () -> Unit) =
    CompositionLocalProvider(LocalInk provides color, content = content)

@Composable
fun ink(): Color = LocalInk.current.takeIf { it != Color.Unspecified } ?: C.foreground

private class Outline(val path: Path, val fill: Boolean, val stroke: Float)
private class Drawing(val box: Float, val outlines: List<Outline>, val image: ImageBitmap?)

object Art {
    private val named = setOf("icon", "appIcon", "mark", "picture", "shape")
    private val drawings = ConcurrentHashMap<String, Drawing>()
    private val stale = ConcurrentHashMap.newKeySet<String>()
    private val asked = ConcurrentHashMap.newKeySet<String>()
    private val era = AtomicInteger()
    private val usual by lazy { keep(JSONObject(Main.call("", json("icons" to "usual").toString()))) }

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

    fun has(name: String) = drawings.containsKey(name)

    suspend fun warm() = offMain { usual }

    fun gather(path: String, said: JSONObject) {
        val names = mutableSetOf<String>()
        collect(said, names)
        sketch(names)
        val own = lacking(names)
        if (own.isEmpty()) return
        if (!mirrors(File(path).name)) return trace(path, own)
        val fresh = own.filter(asked::add)
        if (fresh.isNotEmpty()) thread {
            trace(path, fresh)
            Handler(Looper.getMainLooper()).post { turn++ }
        }
    }

    fun load(names: Collection<String>) {
        val path = Look.path
        sketch(names)
        trace(path, lacking(names))
    }

    private fun collect(value: Any?, names: MutableSet<String>) {
        when (value) {
            is JSONObject -> for (key in value.keys()) {
                val inner = value.opt(key)
                if (inner !is String) collect(inner, names) else if (key in named && inner.length in 1..80) names.add(inner)
            }
            is JSONArray -> for (at in 0 until value.length()) collect(value.opt(at), names)
        }
    }

    private fun lacking(names: Collection<String>) = names.filter { it.isNotEmpty() && (!has(it) || it in stale) }

    private fun sketch(names: Collection<String>) {
        val missing = lacking(names)
        if (missing.isNotEmpty()) keep(JSONObject(Main.call("", json("icons" to "named", "names" to missing).toString())))
    }

    private fun trace(path: String, names: Collection<String>) {
        if (names.isEmpty()) return
        val began = era.get()
        val found = JSONObject(Main.call(path, screen("draw", "names" to names.toList()).toString()))
        if (began == era.get()) keep(found)
    }

    fun keep(found: JSONObject) {
        for (name in found.keys()) {
            drawings[name] = drawing(found.optJSONObject(name) ?: continue)
            stale.remove(name)
        }
    }

    private var turn by mutableIntStateOf(0)

    fun expire() {
        era.incrementAndGet()
        asked.clear()
        stale.addAll(drawings.keys.filter { it.startsWith("custom") })
    }

    @Composable
    fun Show(name: String, size: Dp, tint: Color, modifier: Modifier, round: Boolean) {
        var kept by remember(name, turn) { mutableStateOf(drawings[name]) }
        val shown = remember(name) { Animatable(if (kept == null) 0f else 1f) }
        val art = kept
        if (art == null) {
            LaunchedEffect(name, turn) {
                offMain { load(listOf(name)) }
                kept = drawings[name]
            }
            return Spacer(modifier.size(size))
        }
        if (shown.value < 1f) LaunchedEffect(name) { if (Look.still) shown.snapTo(1f) else shown.animateTo(1f, tween(120)) }
        val room = (if (shown.value < 1f) modifier.alpha(shown.value) else modifier).size(size)
        if (art.image != null) {
            Image(art.image, null, if (round) room.clip(CircleShape) else room, contentScale = if (round) ContentScale.Crop else ContentScale.Fit)
            return
        }
        Canvas(room) { lines(art, this.size.minDimension, tint) }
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
