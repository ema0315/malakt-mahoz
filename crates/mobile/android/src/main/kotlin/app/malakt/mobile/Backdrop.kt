package app.malakt.mobile

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private val clear get() = 1f - Look.data.optInt("clear", 40) / 100f

fun glass(color: Color): Color = if (Look.scene.isEmpty()) color else color.copy(alpha = color.alpha * clear)

@Composable
fun Backdrop() {
    val scene = Look.scene
    if (scene.isEmpty()) return
    val context = LocalContext.current
    val dark = Look.dark
    val blur = Look.data.optInt("blur", 30)
    var picture by remember { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(scene, dark, blur) {
        picture = withContext(Dispatchers.IO) { runCatching { readScene(context, scene, dark, 960)?.let { soft(it, blur * .12f).asImageBitmap() } }.getOrNull() }
    }
    Box(Modifier.fillMaxSize()) {
        picture?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
        Box(Modifier.fillMaxSize().background(C.background.copy(alpha = clear * .45f)))
    }
}

private fun soft(image: Bitmap, sigma: Float): Bitmap {
    val wide = minOf(480, image.width)
    val small = Bitmap.createScaledBitmap(image, wide, (image.height * wide / image.width.toFloat()).roundToInt().coerceAtLeast(1), true)
    if (sigma < .5f) return small
    val pixels = IntArray(small.width * small.height)
    small.getPixels(pixels, 0, small.width, 0, 0, small.width, small.height)
    val radius = (sigma * 1.2f).roundToInt().coerceAtLeast(1)
    repeat(3) {
        spread(pixels, small.width, small.height, radius, true)
        spread(pixels, small.width, small.height, radius, false)
    }
    return Bitmap.createBitmap(pixels, small.width, small.height, Bitmap.Config.ARGB_8888)
}

private fun spread(pixels: IntArray, wide: Int, high: Int, radius: Int, across: Boolean) {
    val lines = if (across) high else wide
    val length = if (across) wide else high
    val step = if (across) 1 else wide
    val line = IntArray(length)
    val span = radius * 2 + 1
    for (at in 0 until lines) {
        val start = if (across) at * wide else at
        for (i in 0 until length) line[i] = pixels[start + i * step]
        var red = 0
        var green = 0
        var blue = 0
        for (i in -radius..radius) {
            val color = line[i.coerceIn(0, length - 1)]
            red += color shr 16 and 255
            green += color shr 8 and 255
            blue += color and 255
        }
        for (i in 0 until length) {
            pixels[start + i * step] = (255 shl 24) or (red / span shl 16) or (green / span shl 8) or (blue / span)
            val next = line[(i + radius + 1).coerceAtMost(length - 1)]
            val gone = line[(i - radius).coerceAtLeast(0)]
            red += (next shr 16 and 255) - (gone shr 16 and 255)
            green += (next shr 8 and 255) - (gone shr 8 and 255)
            blue += (next and 255) - (gone and 255)
        }
    }
}

fun Modifier.swipes(right: () -> Unit, left: () -> Unit): Modifier = composed {
    val go by rememberUpdatedState(right to left)
    pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            var far = 0f
            val start = awaitHorizontalTouchSlopOrCancellation(down.id) { change, over ->
                far = over
                change.consume()
            } ?: return@awaitEachGesture
            val whole = horizontalDrag(start.id) { change ->
                far += change.positionChange().x
                change.consume()
            }
            if (!whole) return@awaitEachGesture
            if (far > 72.dp.toPx()) go.first() else if (far < -72.dp.toPx()) go.second()
        }
    }
}

fun Modifier.edgeBack(drag: (Float) -> Unit, release: () -> Unit): Modifier = composed {
    pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            if (down.position.x > 28.dp.toPx()) return@awaitEachGesture
            val start = awaitHorizontalTouchSlopOrCancellation(down.id) { change, _ -> change.consume() } ?: return@awaitEachGesture
            horizontalDrag(start.id) { change ->
                drag(change.positionChange().x)
                change.consume()
            }
            release()
        }
    }
}
