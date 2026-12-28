package app.malakt.mobile

import android.media.AudioAttributes
import android.media.AudioManager
import android.media.MediaPlayer
import android.view.KeyEvent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.coerceAtLeast
import androidx.compose.ui.unit.coerceIn
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.asin
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject

private val PANEL = hex("#0b0b0e")
private val LAMP_WORK = hex("#ffb224")
private val LAMP_REST = hex("#4ade80")
private val CARD_TOP = hex("#2b2b30")
private val CARD_BOTTOM = hex("#1f1f23")
private val CARD_INK = hex("#f4f4f5")
private val TOMATO = hex("#e5432e")
private val UNRIPE = hex("#5fb04a")
private val LEAF = hex("#2f7d3a")
private val VERMILION = hex("#d9412b")
private val PRESETS = listOf(60, 180, 300, 600, 1800)
private const val TURN = (2 * PI).toFloat()

private val DOTS = listOf(
    listOf(0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e), listOf(0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e), listOf(0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f),
    listOf(0x1e, 0x01, 0x01, 0x0e, 0x01, 0x01, 0x1e), listOf(0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02), listOf(0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e),
    listOf(0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e), listOf(0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08), listOf(0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e),
    listOf(0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c),
)
private val SEGMENTS = listOf(0b1111110, 0b0110000, 0b1101101, 0b1111001, 0b0110011, 0b1011011, 0b1011111, 0b1110000, 0b1111111, 0b1111011)

class ClockDress(row: JSONObject? = null) {
    val back = row?.text("back").orEmpty()
    val accent = row?.text("accent")?.takeIf { it.isNotEmpty() }?.let(::hex)
    val ink = row?.text("ink")?.takeIf { it.isNotEmpty() }?.let(::hex)
    val font = row?.text("font").orEmpty()

    fun ground(face: String) = when (back) {
        "" -> face
        "progress" -> "minimal"
        else -> back
    }

    fun type(size: TextUnit, color: Color) = TextStyle(
        color = color, fontSize = size, textAlign = TextAlign.Center,
        fontFamily = when (font) {
            "sans", "bold" -> Look.family
            "serif" -> FontFamily.Serif
            "light" -> FontFamily.SansSerif
            else -> Look.mono
        },
        fontWeight = when (font) {
            "bold" -> FontWeight.Bold
            "light" -> FontWeight.Light
            else -> null
        },
    )
}

object Chime {
    val players = mutableMapOf<String, MediaPlayer>()
    private val rung = mutableSetOf<String>()

    fun first(id: String) = rung.add(id)

    fun heard(m: Mobile, state: JSONObject) {
        for (chime in state.rows("chimes")) if (first(chime.text("id"))) ring(m, chime)
    }

    fun ring(m: Mobile, sound: JSONObject) = m.run {
        val owner = sound.text("owner")
        val next = MediaPlayer()
        try {
            next.setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ALARM).build())
            m.copied(native("clock_sound", "owner" to owner, "field" to sound.text("field"))) { file, _ ->
                file.inputStream().use { next.setDataSource(it.fd) }
                offMain { next.prepare() }
            }
            next.start()
        } catch (failure: Throwable) {
            next.release()
            throw failure
        }
        players.put(owner, next)?.release()
        m.scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try { delay(10_000) } finally {
                if (players[owner] === next) players.remove(owner)
                next.release()
            }
        }
    }
}

data class Moment(
    val label: String = "",
    val secs: Int = 0,
    val units: List<String> = emptyList(),
    val countdown: Boolean = true,
    val progress: Float = 0f,
    val color: Color = Color.Unspecified,
    val work: Boolean = true,
    val dim: Boolean = false,
    val running: Boolean = false,
    val dress: ClockDress = ClockDress(),
    val w: Dp = 0.dp,
    val h: Dp = 0.dp,
) {
    val share get() = progress.coerceIn(0f, 1f)
    val lamp get() = (dress.accent ?: if (work) LAMP_WORK else LAMP_REST).copy(alpha = if (dim) .45f else 1f)
    val ink get() = if (dim) C.mutedText else C.foreground
    fun ink(face: String) = when {
        dim -> C.mutedText
        else -> dress.ink ?: dress.accent?.takeIf { face == "minimal" || face == "jacket" || face == "tomato" } ?: C.foreground
    }

    val card: Dp
        get() {
            val colons = label.count { it == ':' }.toFloat()
            val digits = label.length - colons
            val units = (digits + colons * .4f + (digits + colons - 1) * .12f).coerceAtLeast(1f)
            return minOf(w * .86f / units, h * .5f / 1.45f).coerceIn(20.dp, 140.dp)
        }
}

private fun Color.fade(alpha: Float) = copy(alpha = this.alpha * alpha)

class TimeStyle(val width: Dp?, val height: Dp?, val font: Dp)

private fun fixed(width: Int, height: Int, font: Int) = TimeStyle(u(width), u(height), u(font))

private fun timeStyle(face: String, r: Moment): TimeStyle {
    val long = r.label.length > 5
    return when (face) {
        "jacket" -> if (long) fixed(160, 44, 30) else fixed(160, 52, 42)
        "analog", "roman", "hourglass", "tomato" -> if (long) fixed(150, 34, 24) else fixed(150, 36, 28)
        "dots", "segments", "kanji" -> TimeStyle(null, null, u(40))
        "flip" -> TimeStyle(null, r.card * 1.45f, r.card * 1.05f)
        "minimal" -> {
            val font = minOf(r.w * .84f / (.6f * r.label.length.coerceAtLeast(1)), r.h * .5f).coerceAtLeast(24.dp)
            TimeStyle(null, font * 1.1f, font)
        }
        else -> fixed(176, 52, 40)
    }
}

private fun DrawScope.trace(points: List<Offset>, width: Float, color: Color) {
    val path = Path()
    points.forEachIndexed { at, point -> if (at == 0) path.moveTo(point.x, point.y) else path.lineTo(point.x, point.y) }
    drawPath(path, color, style = Stroke(width))
}

private fun DrawScope.shape(points: List<Offset>, color: Color) {
    val path = Path()
    points.forEachIndexed { at, point -> if (at == 0) path.moveTo(point.x, point.y) else path.lineTo(point.x, point.y) }
    path.close()
    drawPath(path, color)
}

private fun DrawScope.p(px: Float) = u(px).toPx()

private fun spot(center: Offset, radius: Float, turn: Float): Offset {
    val angle = TURN * turn - TURN / 4
    return Offset(center.x + radius * cos(angle), center.y + radius * sin(angle))
}

private fun circle(center: Offset, radius: Float, from: Float = 0f, to: Float = 1f): List<Offset> {
    val steps = max(2, ceil(abs(to - from) * 120).toInt())
    return List(steps + 1) { spot(center, radius, from + (to - from) * it / steps) }
}

fun hands(secs: Int, countdown: Boolean): Pair<Float, Float> {
    val minute = max(secs, 0) % 3600 / 3600f
    val second = max(secs, 0) % 60 / 60f
    return if (countdown) (1 - minute) % 1f to (1 - second) % 1f else minute to second
}

private fun bulb(depth: Float) = sin(depth.coerceIn(0f, 1f) * TURN / 4).pow(.8f)

fun sandLevel(share: Float): Float {
    val steps = 200
    val widths = List(steps) { bulb((it + .5f) / steps) }
    val whole = widths.sum() * share.coerceIn(0f, 1f)
    var sum = 0f
    widths.forEachIndexed { at, width ->
        sum += width
        if (sum >= whole) return (at + 1f) / steps
    }
    return 1f
}

@Composable
private fun Ring(progress: Float, color: Color, modifier: Modifier) {
    val back = C.muted
    Canvas(modifier) {
        val radius = (size.minDimension - p(8f)) / 2
        trace(circle(center, radius), p(8f), back)
        if (progress > 0) trace(circle(center, radius, 0f, min(progress, 1f)), p(8f), color)
    }
}

@Composable
private fun Glass(progress: Float, modifier: Modifier) {
    val dark = Look.dark
    val tint = C.background
    Canvas(modifier) {
        val radius = size.minDimension / 2
        drawCircle(Brush.verticalGradient(listOf(tint.copy(alpha = if (dark) .18f else .3f), tint.copy(alpha = if (dark) .5f else .62f))), radius)
        trace(circle(center, radius - p(.75f)), p(1.5f), Color.White.copy(alpha = if (dark) .28f else .6f))
        trace(circle(center, radius - p(3f)), p(1f), Color.Black.copy(alpha = .1f))
        trace(circle(center, radius - p(4.5f), .78f, .97f), p(3f), Color.White.copy(alpha = .75f))
        trace(circle(center, radius - p(4.5f), .3f, .44f), p(2f), Color.White.copy(alpha = .35f))
        if (progress > 0) trace(circle(center, radius - p(10f), 0f, min(progress, 1f)), p(2.5f), Color.White.copy(alpha = .9f))
    }
}

@Composable
private fun Dial(r: Moment, roman: Boolean, status: String) {
    val size = minOf(r.w * .9f, r.h - u(if (roman) 64 else 84)).coerceAtLeast(110.dp)
    val ink = C.foreground
    val plate = C.muted
    Box(Modifier.size(size), Alignment.TopCenter) {
        Canvas(Modifier.fillMaxSize()) {
            val radius = this.size.minDimension / 2 - p(1f)
            val (minute, second) = hands(r.secs, r.countdown)
            if (roman) romanPlate(radius, ink) else plate(r, radius, minute, ink, plate)
            val hours = min(r.secs / 3600, 6)
            for (at in 0 until hours) {
                val across = (at - (hours - 1) / 2f) * p(9f)
                shape(circle(Offset(center.x + across, center.y - radius * .3f), p(2.5f)), ink.fade(.7f))
            }
            val reach = if (roman) .56f else .8f
            trace(listOf(spot(center, radius * .1f, minute + .5f), spot(center, radius * reach, minute)), p(if (roman) 3f else 3.5f), ink)
            trace(
                listOf(spot(center, radius * .16f, second + .5f), spot(center, radius * (reach + .06f), second)), p(1.25f),
                if (roman) r.color else ink.fade(.55f),
            )
            shape(circle(center, p(4.5f)), ink)
            shape(circle(center, p(1.75f)), plate)
        }
        if (roman) BasicText(
            status, Modifier.padding(top = size / 2 * 1.26f),
            style = style(Size.XS, C.mutedText).copy(fontFamily = FontFamily.Serif), maxLines = 1,
        )
    }
}

private fun DrawScope.plate(r: Moment, radius: Float, minute: Float, ink: Color, back: Color) {
    shape(circle(center, radius), back.fade(.7f))
    val whole = r.countdown && r.secs % 3600 == 0
    val from = if (whole || !r.countdown) 0f else minute
    val to = if (whole) (if (r.secs > 0) 1f else 0f) else if (r.countdown) 1f else minute
    if (to - from > .001f) shape(listOf(center) + circle(center, radius * .86f, from, to), r.color.fade(.85f))
    for (at in 0 until 60) {
        val long = at % 5 == 0
        trace(
            listOf(spot(center, radius * (if (long) .88f else .93f), at / 60f), spot(center, radius * .97f, at / 60f)), p(if (long) 2f else 1f),
            ink.fade(if (long) .85f else .35f),
        )
    }
}

private fun DrawScope.romanPlate(radius: Float, ink: Color) {
    trace(circle(center, radius - p(1f)), p(2f), ink)
    trace(circle(center, radius - p(5f)), p(.75f), ink.fade(.6f))
    trace(circle(center, radius * .66f), p(.75f), ink.fade(.35f))
    for (at in 0 until 60) {
        val long = at % 5 == 0
        trace(
            listOf(spot(center, radius * (if (long) .6f else .63f), at / 60f), spot(center, radius * .66f, at / 60f)), p(if (long) 1.5f else .75f),
            ink.fade(if (long) .8f else .4f),
        )
    }
    listOf("I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII").forEachIndexed { at, text ->
        numeral(radius, text, TURN * (at + 1) / 12, ink)
    }
}

private fun DrawScope.numeral(radius: Float, text: String, angle: Float, ink: Color) {
    val height = radius * .17f
    val gap = .16f * height
    fun wide(letter: Char) = (if (letter == 'I') .2f else .62f) * height
    val total = text.map(::wide).sum() + gap * (text.length - 1)
    fun place(x: Float, y: Float): Offset {
        val along = radius * .81f + y
        return Offset(center.x + along * sin(angle) + x * cos(angle), center.y - along * cos(angle) + x * sin(angle))
    }
    val top = height / 2
    val bottom = -height / 2
    val thick = max(radius * .026f, 1.6f * density)
    val thin = max(radius * .011f, .8f * density)
    var left = -total / 2
    for (letter in text) {
        val right = left + wide(letter)
        val mid = (left + right) / 2
        when (letter) {
            'I' -> trace(listOf(place(mid, top), place(mid, bottom)), thick, ink)
            'V' -> {
                trace(listOf(place(left, top), place(mid, bottom)), thick, ink)
                trace(listOf(place(right, top), place(mid, bottom)), thin, ink)
            }
            else -> {
                trace(listOf(place(left, top), place(right, bottom)), thick, ink)
                trace(listOf(place(right, top), place(left, bottom)), thin, ink)
            }
        }
        left = right + gap
    }
    val over = .12f * height
    for (y in listOf(top, bottom)) trace(listOf(place(-total / 2 - over, y), place(total / 2 + over, y)), thin, ink)
}

@Composable
private fun ColumnScope.Hourglass(r: Moment) {
    val ink = C.foreground
    Canvas(Modifier.fillMaxWidth().weight(1f)) {
        val tall = min(size.height - p(16f), size.width * 1.5f)
        val half = tall / 2
        val wide = tall * .3f
        val neck = p(3f)
        val x = center.x
        val y = center.y
        fun side(depth: Float, pad: Float) = max(neck + (wide - neck) * bulb(depth) - pad, neck * .6f)
        fun level(depth: Float, up: Boolean) = if (up) y - half * depth else y + half * depth
        fun body(from: Float, to: Float, up: Boolean, pad: Float): List<Offset> {
            val depths = List(41) { from + (to - from) * it / 40 }
            return depths.map { Offset(x - side(it, pad), level(it, up)) } + depths.reversed().map { Offset(x + side(it, pad), level(it, up)) }
        }
        for (up in listOf(true, false)) shape(body(0f, 1f, up, 0f), ink.fade(.06f))
        val sand = sandLevel(1 - r.share)
        if (r.share < 1) shape(body(0f, sand * .94f, true, p(4f)), r.color)
        if (r.share > 0) shape(body(sand * .94f + .03f, .97f, false, p(4f)), r.color)
        if (r.running && r.share > 0 && r.share < 1) trace(listOf(Offset(x, y - neck), Offset(x, level(.97f, false))), p(1.5f), r.color)
        for (up in listOf(true, false)) for (sign in listOf(-1f, 1f)) {
            trace(List(41) { Offset(x + sign * side(it / 40f, 0f), level(it / 40f, up)) }, p(2f), ink.fade(.8f))
        }
        for (at in listOf(y - half, y + half)) drawRoundRect(
            ink, Offset(x - wide - p(8f), at - p(3.5f)), androidx.compose.ui.geometry.Size(2 * wide + p(16f), p(7f)), CornerRadius(p(3.5f)),
        )
    }
}

@Composable
private fun ColumnScope.Tomato(r: Moment) {
    Canvas(Modifier.fillMaxWidth().weight(1f)) {
        val left = 1 - r.share
        val color = if (r.work) TOMATO else UNRIPE
        val radius = min((size.height - p(30f)) / 2, size.width * .36f)
        val rx = radius * 1.08f
        val ry = radius * .94f
        val x = center.x
        val y = center.y + p(10f)
        fun arc(from: Float, to: Float) = List(97) { step ->
            val angle = from + (to - from) * step / 96
            Offset(x + rx * cos(angle), y + ry * sin(angle))
        }
        shape(arc(0f, TURN), color.fade(.2f))
        if (left > 0) {
            val from = asin((1 - 2 * left).coerceIn(-1f, 1f))
            shape(arc(from, TURN / 2 - from), color.fade(if (r.dim) .55f else 1f))
        }
        shape(
            List(33) { step ->
                val angle = TURN * step / 32
                Offset(x - rx * .42f + rx * .2f * cos(angle), y - ry * .38f + ry * .11f * sin(angle))
            },
            Color.White.copy(alpha = .22f),
        )
        val top = Offset(x, y - ry + radius * .07f)
        trace(listOf(top, Offset(x + radius * .05f, y - ry - radius * .2f)), radius * .07f, LEAF)
        fun flat(point: Offset) = Offset(point.x, top.y + (point.y - top.y) * .55f)
        for (at in 0 until 5) {
            val turn = at / 5f + .1f
            shape(
                listOf(top, flat(spot(top, radius * .16f, turn - .08f)), flat(spot(top, radius * .4f, turn)), flat(spot(top, radius * .16f, turn + .08f))), LEAF,
            )
        }
    }
}

@Composable
private fun Glyphs(label: String, color: Color, dots: Boolean, modifier: Modifier) {
    Canvas(modifier) {
        val digit = if (dots) 5 / 7f else .54f
        val colon = if (dots) 1 / 7f else .16f
        val gap = if (dots) 1.4f / 7 else .16f
        val colons = label.count { it == ':' }
        val units = (label.length - colons) * digit + colons * colon + (label.length - 1) * gap
        val tall = max(min(size.width / max(units, .1f), size.height), p(5.6f))
        var x = center.x - units * tall / 2
        val y = center.y - tall / 2
        for (letter in label) {
            val wide = (if (letter == ':') colon else digit) * tall
            val box = Rect(x, y, x + wide, y + tall)
            if (dots) paintDots(letter, box, color) else paintSegments(letter, box, color)
            x += wide + gap * tall
        }
    }
}

private fun DrawScope.paintDots(letter: Char, box: Rect, color: Color) {
    val cell = box.height / 7
    fun dot(column: Int, row: Int, on: Boolean) {
        val center = Offset(box.left + (column + .5f) * cell, box.top + (row + .5f) * cell)
        if (on) drawCircle(color.fade(.14f), cell * .56f, center)
        drawCircle(if (on) color else Color.White.copy(alpha = .055f), cell * .34f, center)
    }
    val digit = letter.digitToIntOrNull() ?: return listOf(2, 4).forEach { dot(0, it, true) }
    DOTS[digit].forEachIndexed { row, bits -> for (column in 0 until 5) dot(column, row, bits shr (4 - column) and 1 == 1) }
}

private fun DrawScope.paintSegments(letter: Char, box: Rect, color: Color) {
    fun lean(x: Float, y: Float) = Offset(x + (box.center.y - y) * .09f, y)
    val digit = letter.digitToIntOrNull()
    if (digit == null) {
        val half = box.width * .31f
        val x = box.center.x
        for (at in listOf(.32f, .68f)) {
            val y = box.top + box.height * at
            shape(listOf(lean(x - half, y - half), lean(x + half, y - half), lean(x + half, y + half), lean(x - half, y + half)), color)
        }
        return
    }
    val thick = box.width * .2f
    val gap = thick * .14f
    val k = thick / 2
    fun across(from: Float, to: Float, y: Float): List<Offset> {
        val a = from + gap
        val b = to - gap
        return listOf(lean(a, y), lean(a + k, y - k), lean(b - k, y - k), lean(b, y), lean(b - k, y + k), lean(a + k, y + k))
    }
    fun down(x: Float, from: Float, to: Float): List<Offset> {
        val a = from + gap
        val b = to - gap
        return listOf(lean(x, a), lean(x + k, a + k), lean(x + k, b - k), lean(x, b), lean(x - k, b - k), lean(x - k, a + k))
    }
    val left = box.left + k
    val right = box.right - k
    val top = box.top + k
    val mid = box.center.y
    val bottom = box.bottom - k
    listOf(
        across(left, right, top), down(right, top, mid), down(right, mid, bottom), across(left, right, bottom), down(left, mid, bottom), down(left, top, mid),
        across(left, right, mid),
    ).forEachIndexed { at, bar -> shape(bar, if (SEGMENTS[digit] shr (6 - at) and 1 == 1) color else Color.White.copy(alpha = .05f)) }
}

@Composable
private fun sized(font: Dp): TextUnit = with(androidx.compose.ui.platform.LocalDensity.current) { font.toSp() }

@Composable
private fun FlipCard(letter: String, wide: Dp, dress: ClockDress) {
    val tall = wide * 1.45f
    val half = tall / 2
    val turn = remember { Animatable(1f) }
    var before by remember { mutableStateOf(letter) }
    LaunchedEffect(letter) {
        if (before == letter) return@LaunchedEffect
        if (!Look.still) {
            turn.snapTo(0f)
            turn.animateTo(1f, tween(420, easing = LinearEasing))
        }
        before = letter
    }
    val fold = (turn.value * 2).coerceIn(0f, 1f).pow(2)
    val fall = 1 - (1 - (turn.value * 2 - 1).coerceIn(0f, 1f)).pow(2)
    val round = wide * .12f
    @Composable
    fun Half(text: String, upper: Boolean, high: Dp, shade: Float = 0f) = Box(
        Modifier.offset(y = if (upper) half - high else half).size(wide, high)
            .clip(if (upper) RoundedCornerShape(round, round, 0.dp, 0.dp) else RoundedCornerShape(0.dp, 0.dp, round, round))
            .background(if (upper) CARD_TOP else CARD_BOTTOM).clipToBounds(),
    ) {
        Box(Modifier.wrapContentSize(Alignment.TopStart, true).offset(y = if (upper) high - half else -half).size(wide, tall), Alignment.Center) {
            BasicText(text, style = dress.type(sized(wide * 1.05f), dress.ink ?: dress.accent ?: CARD_INK), maxLines = 1)
        }
        if (shade > 0) Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = shade)))
    }
    Box(Modifier.size(wide, tall).rise(Rise.Mid, round)) {
        Half(letter, true, half)
        Half(letter, false, half)
        if (turn.value < 1f) {
            Half(before, false, half)
            Half(before, true, half * (1 - fold), .35f * fold)
            Half(letter, false, half * fall)
        }
        Box(Modifier.offset(y = half - .625.dp).size(wide, 1.25.dp).background(Color.Black.copy(alpha = .55f)))
    }
}

@Composable
private fun Flip(r: Moment) {
    val wide = r.card
    Row(horizontalArrangement = Arrangement.spacedBy(wide * .12f), verticalAlignment = Alignment.CenterVertically) {
        r.label.forEach { letter ->
            if (letter == ':') Column(Modifier.width(wide * .4f), Arrangement.spacedBy(wide * .29f), Alignment.CenterHorizontally) {
                repeat(2) { Box(Modifier.size(wide * .13f).background(CARD_TOP, CircleShape)) }
            } else FlipCard(letter.toString(), wide, r.dress)
        }
    }
}

@Composable
private fun Tategaki(r: Moment) {
    val big = r.units.dropLast(1).joinToString("") { if (it.endsWith("時")) it + "間" else it }
    val rows = big.length.coerceAtLeast(4)
    val font = minOf(r.h * .72f / (rows * 1.12f), r.w * .17f).coerceAtLeast(14.dp)
    @Composable
    fun Upright(text: String, size: Dp, color: Color) = Column(horizontalAlignment = Alignment.CenterHorizontally) {
        text.forEach {
            Box(Modifier.height(size * 1.12f), Alignment.Center) {
                BasicText(
                    it.toString(), Modifier.wrapContentSize(unbounded = true), r.dress.type(sized(size), color).let { if (r.dress.font.isEmpty()) it.copy(fontFamily = FontFamily.Serif) else it },
                    overflow = TextOverflow.Visible, softWrap = false, maxLines = 1,
                )
            }
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(font * .45f)) {
        Upright(r.units.lastOrNull().orEmpty(), font * .58f, C.mutedText)
        Box(Modifier.size(u(2), font * 1.12f * rows).background((r.dress.accent ?: VERMILION).copy(alpha = .22f))) {
            Box(Modifier.fillMaxWidth().fillMaxHeight(r.share).background(r.dress.accent ?: VERMILION))
        }
        Upright(big, font, r.dress.ink ?: r.ink)
    }
}

@Composable
private fun Track(share: Float, color: Color, back: Color, modifier: Modifier) = Box(modifier.height(u(3)).clip(CircleShape).background(back)) {
    Box(Modifier.fillMaxHeight().fillMaxWidth(share).background(color, CircleShape))
}

@Composable
private fun BoxScope.Flash(flash: Int, color: Color, round: Boolean) {
    if (flash == 0) return
    val glow = remember(flash) { Animatable(0f) }
    LaunchedEffect(flash) {
        repeat(3) {
            glow.snapTo(0f)
            glow.animateTo(1f, tween(800, easing = LinearEasing))
        }
    }
    if (glow.value >= 1f) return
    Box(Modifier.matchParentSize().drawBehind {
        val out = u(10).toPx() * glow.value
        val line = 4.dp.toPx()
        val corner = if (round) size.minDimension / 2 + out else u(14).toPx()
        drawRoundRect(
            color.fade(1 - glow.value), Offset(line / 2 - out, line / 2 - out),
            androidx.compose.ui.geometry.Size(size.width - line + 2 * out, size.height - line + 2 * out), CornerRadius(corner), Stroke(line),
        )
    })
}

class Rounds(val done: Int, val all: Int, val worked: String)

@Composable
fun ClockFace(
    face: String,
    base: Moment,
    status: String,
    modifier: Modifier,
    rounds: Rounds? = null,
    flash: Int = 0,
    change: (() -> Unit)? = null,
    editor: (@Composable (TimeStyle) -> Unit)? = null,
) = BoxWithConstraints(modifier.fillMaxWidth().heightIn(min = u(150)).testTag("face:$face")) {
    val r = base.copy(w = maxWidth, h = maxHeight)
    val within = face == "ring" || face == "jacket"
    @Composable
    fun Status(color: Color) = Txt(status, Modifier.testTag("clock-status"), Size.SM, color, lines = 1)
    @Composable
    fun Dots() {
        if (rounds == null) return
        val layers = LocalLayers.current
        var bounds by remember { mutableStateOf(Rect.Zero) }
        val tell = { layers.tip(rounds.worked, bounds) }
        Row(
            Modifier.onGloballyPositioned { bounds = it.boundsInRoot() }
                .tap(tag = "rounds", label = tr("{done} / {all} 回　{worked}", "done" to rounds.done, "all" to rounds.all, "worked" to rounds.worked), hold = tell, more = "", run = tell),
            Arrangement.spacedBy(s(1)),
        ) {
            repeat(rounds.all) { at ->
                Box(Modifier.size(u(7)).then(if (at < rounds.done) Modifier.background(r.color, CircleShape) else Modifier.border(1.dp, C.border, CircleShape)))
            }
        }
    }
    @Composable
    fun Time(modifier: Modifier = Modifier) {
        val look = timeStyle(face, r)
        if (editor != null) return editor(look)
        val touch = if (change == null) modifier.testTag("time").semantics { contentDescription = r.label }
        else modifier.press("time", r.label, active = C.muted, corner = Round.md, run = change)
        when (face) {
            "dots", "segments" -> Glyphs(r.label, r.lamp, face == "dots", touch.fillMaxSize())
            "flip" -> Box(touch) { Flip(r) }
            "kanji" -> Box(touch) { Tategaki(r) }
            else -> Box(
                touch.then(if (look.width == null) Modifier.fillMaxWidth() else Modifier.width(look.width)).then(if (look.height == null) Modifier else Modifier.height(look.height)),
                Alignment.Center,
            ) { BasicText(r.label, style = r.dress.type(sized(look.font), r.ink(face)), softWrap = false, maxLines = 1) }
        }
    }
    @Composable
    fun Middle(gap: Dp, content: @Composable ColumnScope.() -> Unit) =
        Column(Modifier.fillMaxSize(), Arrangement.spacedBy(gap, Alignment.CenterVertically), Alignment.CenterHorizontally, content)
    @Composable
    fun Disc(side: Dp, modifier: Modifier, back: @Composable () -> Unit, tone: Color) = Box(modifier.size(side), Alignment.Center) {
        back()
        Column(verticalArrangement = Arrangement.spacedBy(s(1)), horizontalAlignment = Alignment.CenterHorizontally) {
            Status(tone)
            Time()
            Dots()
        }
        Flash(flash, r.color, true)
    }
    val show: @Composable (String) -> Unit = { kind ->
        when (kind) {
            "jacket" -> Middle(s(1)) {
                val side = minOf(r.w * .74f, r.h * .96f).coerceAtLeast(150.dp)
                Disc(side, Modifier.rise(Rise.High, side / 2), { Glass(r.progress, Modifier.fillMaxSize()) }, C.foreground.copy(alpha = .75f))
            }
            "analog" -> Middle(s(1)) { Dial(r, false, ""); Time(); Status(C.mutedText); Dots() }
            "roman" -> Middle(s(1)) { Dial(r, true, status); Time(); Dots() }
            "hourglass" -> Middle(s(1)) { Hourglass(r); Time(); Status(C.mutedText) }
            "tomato" -> Middle(s(1)) { Tomato(r); Time(); Status(C.mutedText); Dots() }
            "dots", "segments" -> Middle(s(2)) {
                Column(
                    Modifier.fillMaxWidth().weight(1f).panel(PANEL, Color.White.copy(alpha = .08f), u(14)).padding(u(14)), Arrangement.spacedBy(s(2)),
                    Alignment.CenterHorizontally,
                ) {
                    Txt(status, Modifier.testTag("clock-status"), Size.XS, r.lamp.fade(.7f), lines = 1)
                    Time(Modifier.weight(1f))
                    Track(r.share, r.lamp, r.lamp.fade(.14f), Modifier.fillMaxWidth())
                }
                Dots()
            }
            "kanji" -> Middle(s(3)) { Time(); Status(C.mutedText); Dots() }
            "flip" -> Middle(s(3)) { Status(C.mutedText); Time(); Track(r.share, r.color, C.muted, Modifier.fillMaxWidth(.5f)); Dots() }
            "minimal" -> Middle(s(1)) { Status(C.mutedText); Time(); Dots() }
            else -> Middle(s(1)) { Disc(minOf(u(188), r.w, r.h), Modifier, { Ring(r.progress, r.color, Modifier.fillMaxSize()) }, C.mutedText) }
        }
    }
    AnimatedContent(
        face, transitionSpec = {
            if (Look.still) EnterTransition.None togetherWith ExitTransition.None else fadeIn(tween(220, easing = Quint)) togetherWith fadeOut(tween(60))
        }, label = "face",
    ) { show(it) }
    if (!within) Flash(flash, r.color, false)
}

@Composable
fun BoxScope.ClockBack(m: Mobile, face: String, owner: String, share: Float, color: Color) {
    if (face == "scene") view(m, screen("clock_back", "owner" to owner))?.let { Scene(it, Modifier.matchParentSize()) }
    if (face == "minimal") Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().fillMaxHeight(share.coerceIn(0f, 1f)).background(color.copy(alpha = .16f)))
    if (face == "jacket") Box(Modifier.matchParentSize().background(C.muted.copy(alpha = .5f)), Alignment.Center) {
        Icon("music", size = u(170), tint = C.mutedText.copy(alpha = .14f))
    }
}

class Ticker(private val m: Mobile, private val focus: Boolean) {
    var state by mutableStateOf(JSONObject())
        private set
    var flash by mutableIntStateOf(0)
        private set
    val running get() = state.optBoolean(if (focus) "active" else "running")

    private suspend fun read(command: String? = null, task: String? = null, length: Int? = null) {
        val was = running
        state = m.send(native("clock", "command" to command, "task" to task, "length" to length))
        if (was && !running && command == null && !Look.still) flash++
        Chime.heard(m, state)
        if (command != null) m.clockChanged()
    }

    fun tick(command: String, task: String? = null, length: Int? = null) = m.run { read(command, task, length) }

    suspend fun follow() {
        do {
            try { read() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { return m.fail(failure.message ?: tr("読み込めませんでした")) }
            delay(1_020 - System.currentTimeMillis() % 1_000)
        } while (running && currentCoroutineContext().isActive)
    }

    fun faces(at: Rect, key: String, set: (JSONObject) -> Unit) = m.run {
        val faces = state.rows(key + "s").map { row -> Choice(row.text("name"), checked = row.text("id") == state.text(key)) { tick(key, row.text("id")) } }
        val rows = m.read(screen("menu", "of" to "clock", "owner" to owner)).rows("items")
        m.layers.menu(at, faces + m.choices(rows, set))
    }

    val owner get() = if (focus) "pomodoro" else "timer"

    suspend fun dress(ask: JSONObject) {
        val done = m.send(ask)
        m.clockChanged()
        done.optJSONObject("ring")?.let { Chime.ring(m, it) }
    }
}

@Composable
private fun ticker(m: Mobile, focus: Boolean): Ticker {
    val clock = remember(m.profile) { Ticker(m, focus) }
    LaunchedEffect(clock, clock.running, m.stamp) { clock.follow() }
    return clock
}

@Composable
private fun ClockBar(title: String = "", back: (() -> Unit)? = null, tools: @Composable RowScope.() -> Unit = {}) =
    Snug {
        if (back != null) Line(Modifier.fillMaxWidth().height(TOUCH).bottomLine().padding(horizontal = s(1)), s(.5f)) {
            Btn(icon = "arrow-left", fill = Fill.Ghost, size = Big.XS, tip = tr("戻る"), run = back)
            Txt(title, Modifier.weight(1f).padding(horizontal = s(1)), Size.SM, lines = 1)
            tools()
        } else Box(Modifier.fillMaxWidth().padding(6.dp), contentAlignment = Alignment.CenterEnd) { Cluster(content = tools) }
    }

@Composable
private fun Toggler(running: Boolean, run: () -> Unit) =
    Btn(icon = if (running) "pause" else "play", size = Big.L, tip = if (running) tr("一時停止") else tr("開始"), tag = "clock-toggle", corner = 99.dp, run = run)

@Composable
private fun Faces(m: Mobile, clock: Ticker, key: String) {
    var field by remember { mutableStateOf("") }
    val file = rememberLauncherForActivityResult(OpenDocument()) { uri ->
        if (uri != null) m.run {
            m.staged(uri) { clock.dress(edit("clock_file", "owner" to clock.owner, "field" to field, "path" to it.absolutePath)) }
        }
    }
    val set: (JSONObject) -> Unit = { next ->
        field = next.text("pick")
        if (field.isEmpty()) m.run { clock.dress(edit("clock_style", "owner" to clock.owner, "set" to next.obj("set"))) }
        else file.launch(arrayOf(if (field == "background") "image/*" else "audio/*"))
    }
    Btn(icon = "palette", fill = Fill.Ghost, size = Big.S, tip = tr("表示テーマ"), place = { clock.faces(it, key, set) }) {}
}

@Composable
fun TimerPage(m: Mobile) {
    val clock = ticker(m, false)
    val state = clock.state
    val run = state.text("run")
    val countdown = state.text("mode") != "stopwatch"
    val dress = ClockDress(state.optJSONObject("style"))
    val color = dress.accent ?: if (run == "done") C.success else C.primary
    var editing by remember { mutableStateOf(false) }
    var draft by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    fun send(command: String) {
        editing = false
        clock.tick(command)
    }
    fun commit() {
        if (!editing) return
        editing = false
        if (draft != state.text("timer")) clock.tick("duration", draft)
    }
    Column(Modifier.fillMaxSize().testTag("timer-page")) {
        ClockBar {
            Btn(icon = "hourglass", fill = Fill.Ghost, size = Big.S, tip = tr("カウントダウン"), tag = "countdown", on = countdown) { send("countdown") }
            Btn(icon = "timer", fill = Fill.Ghost, size = Big.S, tip = tr("ストップウォッチ"), tag = "stopwatch", on = !countdown) { send("stopwatch") }
            Faces(m, clock, "face")
        }
        Box(Modifier.fillMaxWidth().weight(1f)) {
            ClockBack(m, dress.ground(state.text("face")), "timer", state.optDouble("progress", 0.0).toFloat(), color)
            Column(Modifier.fillMaxSize().foot().padding(s(3)), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally) {
                if (!state.has("face")) Spacer(Modifier.weight(1f)) else ClockFace(
                    state.text("face"),
                    Moment(
                        state.text("timer"), state.optInt("seconds"), state.strings("kanji"), countdown, state.optDouble("progress", 0.0).toFloat(), color,
                        run != "done", run == "paused", clock.running, dress,
                    ),
                    state.text("status"), Modifier.weight(1f), flash = clock.flash,
                    change = if (countdown && !clock.running) ({ draft = state.text("timer"); editing = true }) else null,
                    editor = if (!editing) null else ({ look ->
                        Snug {
                            Entry(
                                draft, { draft = it }, Modifier.width(u(176)), tip = tr("時間"), tag = "timer-input", focus = focus, all = true, kind = KeyboardType.Ascii,
                                size = minOf(look.font, u(40)) / rem(1f), middle = true, leave = { editing = false },
                            ) { commit() }
                        }
                        LaunchedEffect(Unit) { focus.requestFocus() }
                    }),
                )
                Wrap(Modifier.heightIn(min = u(28).coerceAtLeast(32.dp)), s(1)) {
                    if (countdown && !clock.running) for (length in PRESETS) Chip(
                        tr("{n} 分", "n" to length / 60), run == "ready" && state.optInt("length") == length, tag = "preset:$length",
                    ) { clock.tick("length", length = length) }
                }
                Line(gap = s(3)) {
                    Box(Modifier.width(reach(rem(2))), Alignment.Center) {
                        Btn(icon = "rotate-ccw", fill = Fill.Ghost, tip = tr("リセット"), enabled = run != "ready") { send("reset") }
                    }
                    Toggler(clock.running) { send(if (clock.running) "hold" else "start") }
                    Box(Modifier.width(reach(rem(2))), Alignment.Center) { if (countdown) Btn(icon = "plus", fill = Fill.Ghost, tip = tr("1 分追加")) { send("add") } }
                }
            }
        }
    }
}

@Composable
fun PomodoroPage(m: Mobile) {
    val clock = ticker(m, true)
    val state = clock.state
    var page by remember { mutableStateOf("") }
    val run = state.text("focusRun")
    val rest = state.optBoolean("rest")
    val dress = ClockDress(state.optJSONObject("focusStyle"))
    val color = dress.accent ?: if (rest) C.success else C.primary
    Column(Modifier.fillMaxSize().testTag("pomodoro-page")) {
        when (page) {
            "tasks" -> {
                ClockBar(tr("タスクを選ぶ"), { page = "" })
                FocusTasks(m, state.text("task")) {
                    clock.tick("select", it)
                    page = ""
                }
            }
            "settings" -> {
                ClockBar(tr("ポモドーロの設定"), { page = "" })
                FocusSettings(m)
            }
            else -> {
                ClockBar {
                    Faces(m, clock, "focusFace")
                    Btn(icon = "settings", fill = Fill.Ghost, size = Big.S, tip = tr("設定"), tag = "pomodoro-settings") { page = "settings" }
                }
                Box(Modifier.fillMaxWidth().weight(1f)) {
                    ClockBack(m, dress.ground(state.text("focusFace")), "pomodoro", state.optDouble("focusProgress", 0.0).toFloat(), color)
                    Column(Modifier.fillMaxSize().foot().padding(s(3)), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally) {
                        if (!state.has("focusFace")) Spacer(Modifier.weight(1f)) else ClockFace(
                            state.text("focusFace"),
                            Moment(
                                state.text("focus"), state.optInt("focusSeconds"), state.strings("focusKanji"), true, state.optDouble("focusProgress", 0.0).toFloat(),
                                color, !rest, run == "paused", clock.running, dress,
                            ),
                            if (run == "paused") tr("{phase}（一時停止中）", "phase" to state.text("phase")) else state.text("phase"), Modifier.weight(1f),
                            Rounds(minOf(state.optInt("done"), state.optInt("rounds")), state.optInt("rounds"), state.text("worked")), clock.flash,
                        )
                        val id = state.text("task")
                        val title = if (id.isEmpty()) tr("タスクなし") else view(m, screen("task", "id" to id))?.text("title").orEmpty()
                        Btn(title, "list-todo", fill = Fill.Ghost, size = Big.S, tip = tr("タスクを選ぶ"), tag = "pomodoro-task") { page = "tasks" }
                        Line(gap = s(3)) {
                            Btn(icon = "square", fill = Fill.Ghost, tip = tr("停止"), enabled = !(run == "ready" && !rest && state.optInt("done") == 0)) { clock.tick("stop") }
                            Toggler(clock.running) { clock.tick(if (clock.running) "pause" else "work") }
                            Btn(icon = "skip-forward", fill = Fill.Ghost, tip = tr("次の段へ")) { clock.tick("skip") }
                        }
                        Music(m)
                    }
                }
            }
        }
    }
}

internal var musicPatience = 3_000L

@Composable
private fun Music(m: Mobile) {
    val audio = LocalContext.current.getSystemService(AudioManager::class.java)
    fun press(code: Int) {
        val played = audio.isMusicActive
        listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP).forEach { audio.dispatchMediaKeyEvent(KeyEvent(it, code)) }
        if (!played) m.scope.launch {
            val started = withTimeoutOrNull(musicPatience) { while (!audio.isMusicActive) delay(100) }
            if (started == null) m.fail(tr("再生中の音楽がありません"))
        }
    }
    Line(gap = s(1)) {
        Btn(icon = "skip-back", fill = Fill.Ghost, size = Big.XS, tip = tr("前の曲"), tint = C.mutedText) { press(KeyEvent.KEYCODE_MEDIA_PREVIOUS) }
        Btn(icon = "music", fill = Fill.Ghost, size = Big.XS, tip = tr("再生中の音楽を再生 / 一時停止"), tag = "music-toggle", tint = C.mutedText) {
            press(KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE)
        }
        Btn(icon = "skip-forward", fill = Fill.Ghost, size = Big.XS, tip = tr("次の曲"), tint = C.mutedText) { press(KeyEvent.KEYCODE_MEDIA_NEXT) }
    }
}

@Composable
private fun FocusTasks(m: Mobile, now: String, pick: (String) -> Unit) = Stack(Modifier.fillMaxSize().foot().padding(s(2))) {
    var query by remember { mutableStateOf("") }
    val scroll = rememberLazyListState()
    @Composable
    fun Row(id: String, title: String, muted: Boolean, modifier: Modifier) = Line(
        modifier.fillMaxWidth()
            .press("focus-task:$id", title, base = if (now == id) C.accent else Color.Transparent, active = C.secondaryHover, corner = Round.md) { pick(id) }
            .padding(horizontal = s(2), vertical = s(1.5f)),
    ) {
        Txt(title, Modifier.weight(1f), color = if (muted) C.mutedText else ink(), lines = 1)
        if (now == id) Icon("check", size = rem(.875f))
    }
    Entry(query, {
        query = it
        scroll.requestScrollToItem(0)
    }, Modifier.fillMaxWidth(), hint = tr("タスクを検索"), icon = "search", small = true, clear = true) {}
    val list = view(m, screen("list", "scope" to "all", "q" to query, "limit" to 200))
    val moving = tween<Float>(Look.span(160), easing = Quint)
    val sliding = tween<IntOffset>(Look.span(160), easing = Quint)
    LazyColumn(Modifier.fillMaxWidth().weight(1f).fadingBar(scroll), scroll, verticalArrangement = Arrangement.spacedBy(s(.5f))) {
        item("none") { Row("", tr("タスクなし"), true, Modifier.animateItem(moving, sliding, moving)) }
        items(list?.rows("rows").orEmpty(), { it.text("id") }) { Row(it.text("id"), it.text("title"), false, Modifier.animateItem(moving, sliding, moving)) }
    }
}

@Composable
private fun FocusSettings(m: Mobile) {
    var values by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(m.stamp) { runCatching { values = m.send(native("edit", "kind" to "focus")).obj("values") } }
    val now = values ?: return
    fun put(key: String, name: String, value: Any) {
        values = now.with(key to value)
        m.act("put", "kind" to "focus", "key" to name, "value" to value)
    }
    @Composable
    fun Row(label: String, control: @Composable () -> Unit) = Line(Modifier.fillMaxWidth().heightIn(min = u(28))) {
        Txt(label, Modifier.weight(1f))
        control()
    }
    @Composable
    fun Stepper(key: String, name: String, shown: (Int) -> String, most: Int, wide: Int = 5) {
        val value = now.optInt(key)
        val less = max(1, value - if (value <= 5) 1 else wide)
        val more = min(most, value + if (value < 5) 1 else wide)
        Line(gap = s(1)) {
            Btn(icon = "minus", fill = Fill.Ghost, size = Big.XS, tip = tr("減らす"), tag = "$name-down", enabled = value > 1) { put(key, name, less) }
            Txt(shown(value), Modifier.width(u(52)), lines = 1, align = TextAlign.Center)
            Btn(icon = "plus", fill = Fill.Ghost, size = Big.XS, tip = tr("増やす"), tag = "$name-up", enabled = value < most) { put(key, name, more) }
        }
    }
    val scroll = rememberScrollState()
    Stack(Modifier.fillMaxSize().clearOfKeys().fadingBar(scroll).verticalScroll(scroll).foot().padding(s(3))) {
        Row(tr("作業")) { Stepper("work", "work", { tr("{n} 分", "n" to it) }, 180) }
        Row(tr("休憩")) { Stepper("short", "short_break", { tr("{n} 分", "n" to it) }, 180) }
        Row(tr("長い休憩")) { Stepper("long", "long_break", { tr("{n} 分", "n" to it) }, 180) }
        Row(tr("長い休憩までの回数")) { Stepper("rounds", "rounds", { tr("{n} 回", "n" to it) }, 12, 1) }
        Row(tr("休憩を自動で始める")) {
            Toggle(now.text("auto") == "true", tip = tr("休憩を自動で始める"), tag = "auto_break") { put("auto", "auto_break", it) }
        }
        if (now.has("work_media")) {
            Box(Modifier.fillMaxWidth().height(1.dp).background(C.border))
            for ((key, label) in listOf("work_media" to tr("作業を始めたときの音楽"), "break_media" to tr("休憩を始めたときの音楽"))) Stack(gap = s(1)) {
                Txt(label)
                Wrap(gap = s(1)) { for ((value, name) in listOf("none" to tr("なし"), "play" to tr("再生"), "pause" to tr("一時停止"))) Chip(name, now.text(key) == value) { put(key, key, value) } }
            }
        }
    }
}
