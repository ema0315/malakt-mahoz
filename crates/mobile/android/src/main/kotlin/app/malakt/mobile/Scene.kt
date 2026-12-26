package app.malakt.mobile

import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.animation.core.withInfiniteAnimationFrameNanos
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

private val moving = setOf("sparkle", "float", "spin", "fall")

@Composable
fun Scene(look: JSONObject, modifier: Modifier = Modifier) = Box(modifier.clipToBounds()) {
    look.rows("layers").forEachIndexed { index, layer -> key(index) { Painted(layer) } }
}

private fun DrawScope.toward(angle: Float, stops: List<Pair<Float, Color>>): Brush {
    val turn = angle * PI.toFloat() / 180f
    val x = sin(turn)
    val y = -cos(turn)
    val half = (abs(size.width * x) + abs(size.height * y)) / 2f
    return Brush.linearGradient(*stops.toTypedArray(), start = center - Offset(x * half, y * half), end = center + Offset(x * half, y * half))
}

private fun even(colors: List<Color>, alpha: Float) = colors.mapIndexed { index, color ->
    index / (colors.size - 1f).coerceAtLeast(1f) to color.copy(alpha = alpha)
}

private fun DrawScope.blend(colors: List<Color>, alpha: Float) =
    if (colors.size == 1) drawRect(colors[0], alpha = alpha) else drawRect(toward(180f, even(colors, alpha)))

@Composable
private fun Painted(layer: JSONObject) {
    val kind = layer.text("kind")
    val colors = layer.strings("colors").map { tint(it, C.foreground) }
    val alpha = layer.optDouble("alpha", 1.0).toFloat()
    when {
        kind == "image" -> {
            val picture = remember(layer.text("bitmap")) {
                val bytes = Base64.decode(layer.text("bitmap"), Base64.DEFAULT)
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            } ?: return
            val scale = when (layer.text("fit")) {
                "contain" -> ContentScale.Fit
                "fill" -> ContentScale.FillBounds
                "none" -> ContentScale.None
                else -> ContentScale.Crop
            }
            Image(picture, null, Modifier.fillMaxSize().alpha(alpha), contentScale = scale)
            Box(Modifier.fillMaxSize().background(C.background.copy(alpha = layer.optDouble("veil").toFloat())))
        }
        kind == "veil" -> Box(Modifier.fillMaxSize().background(C.background.copy(alpha = layer.optDouble(if (Look.dark) "dark" else "light").toFloat())))
        kind in moving -> if (!Look.still) Motes(kind, layer, colors)
        else -> Canvas(Modifier.fillMaxSize()) {
            when (kind) {
                "tint" -> blend(colors, alpha)
                "fade" -> {
                    val angle = layer.optDouble("angle").toFloat()
                    if (colors.size == 1) drawRect(toward(angle, listOf(0f to colors[0].copy(alpha = alpha), .7f to colors[0].copy(alpha = 0f))))
                    else drawRect(toward(angle, even(colors, alpha)))
                }
                "lines" -> {
                    blend(colors.drop(1).ifEmpty { colors }, layer.optDouble("base").toFloat())
                    val wide = layer.optDouble("width").toFloat().dp.toPx()
                    val step = wide + layer.optDouble("gap").toFloat().dp.toPx()
                    var x = -size.height
                    while (step > 0f && x < size.width) {
                        drawLine(colors[0].copy(alpha = alpha), Offset(x, size.height), Offset(x + size.height, 0f), wide * .7071f)
                        x += step
                    }
                }
            }
        }
    }
}

private class Mote(row: JSONObject) {
    val x = row.optDouble("x").toFloat()
    val y = row.optDouble("y").toFloat()
    val size = row.optDouble("size").toFloat()
    val period = row.optDouble("period").toFloat()
    val alpha = row.optDouble("alpha").toFloat()
    val turn = (row.optDouble("turn") * 180 / PI).toFloat()
    val dx = row.optDouble("dx").toFloat()
    val dy = row.optDouble("dy").toFloat()
}

@Composable
private fun Motes(kind: String, layer: JSONObject, colors: List<Color>) {
    val motes = remember(layer) { layer.rows("motes").map(::Mote) }
    val shape = layer.text("shape")
    LaunchedEffect(shape) { withContext(Dispatchers.IO) { Art.load(listOf(shape)) } }
    var time by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(Unit) {
        var start = 0L
        var last = 0L
        while (true) withInfiniteAnimationFrameNanos { now ->
            if (start == 0L) start = now
            if (now - last >= 50_000_000L) {
                last = now
                time = (now - start) / 1e9f
            }
        }
    }
    Canvas(Modifier.fillMaxSize()) {
        val reach = hypot(size.width, size.height)
        motes.forEachIndexed { index, mote ->
            val still = mote.period == 0f
            val turns = if (still) 0f else time / abs(mote.period)
            val swing = if (still) (if (kind == "sparkle") 1f else 0f) else (1f - cos(PI.toFloat() * turns)) / 2f
            val wide = mote.size.dp.toPx()
            var alpha = mote.alpha
            var grow = 1f
            var turn = mote.turn
            var far = 0f
            when (kind) {
                "sparkle" -> {
                    alpha *= .1f + .9f * swing
                    grow = .25f + .75f * swing
                }
                "float" -> far = swing * density
                "spin" -> {
                    grow = 1.8f
                    turn += 360f * (turns % 1f) * if (mote.period < 0f) -1f else 1f
                }
                else -> far = (turns % 1f) * (reach + wide)
            }
            withTransform({
                translate(mote.x * size.width + mote.dx * far - wide / 2, mote.y * size.height + mote.dy * far - wide / 2)
                rotate(turn, Offset(wide / 2, wide / 2))
                scale(grow, grow, Offset(wide / 2, wide / 2))
            }) { with(Art) { stamp(shape, wide, colors[index % colors.size].copy(alpha = alpha.coerceIn(0f, 1f))) } }
        }
    }
}
