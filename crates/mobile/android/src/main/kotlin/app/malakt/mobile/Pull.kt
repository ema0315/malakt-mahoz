package app.malakt.mobile

import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp

fun Density.flung(far: Float, speed: Float): Boolean {
    val fast = 500.dp.toPx()
    return far > 0f && (speed > fast || far > 80.dp.toPx() && speed > -fast)
}

fun Modifier.pulls(start: (Boolean) -> Boolean, drag: (Float) -> Unit, release: (Float, Float) -> Unit): Modifier = composed {
    val go by rememberUpdatedState(Triple(start, drag, release))
    pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val track = VelocityTracker()
            track.addPointerInputChange(down)
            var far = 0f
            val first = awaitHorizontalTouchSlopOrCancellation(down.id) { change, over ->
                if (go.first(over > 0)) {
                    far = over
                    change.consume()
                }
            } ?: return@awaitEachGesture
            go.second(far)
            val whole = horizontalDrag(first.id) { change ->
                track.addPointerInputChange(change)
                far += change.positionChange().x
                go.second(far)
                change.consume()
            }
            if (whole) go.third(far, track.calculateVelocity().x) else go.third(0f, 0f)
        }
    }
}

fun Modifier.pullsDown(leave: () -> Boolean): Modifier = composed {
    val density = LocalDensity.current
    val go by rememberUpdatedState(leave)
    val typing by rememberUpdatedState(WindowInsets.ime.getBottom(density) > 0)
    var pulled by remember { mutableFloatStateOf(0f) }
    suspend fun settle(speed: Float) {
        if (density.flung(pulled, speed) && go()) return
        animate(pulled, 0f, animationSpec = tween(Look.span(200), easing = Quint)) { value, _ -> pulled = value }
    }
    val inside = remember {
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                if (pulled <= 0f || available.y >= 0f) return Offset.Zero
                val back = maxOf(available.y, -pulled)
                pulled += back
                return Offset(0f, back)
            }

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (source != NestedScrollSource.UserInput || available.y <= 0f || typing) return Offset.Zero
                pulled += available.y
                return Offset(0f, available.y)
            }

            override suspend fun onPreFling(available: Velocity): Velocity {
                if (pulled <= 0f) return Velocity.Zero
                settle(available.y)
                return available
            }
        }
    }
    graphicsLayer { translationY = pulled }.nestedScroll(inside)
        .draggable(rememberDraggableState { pulled = maxOf(0f, pulled + it) }, Orientation.Vertical, onDragStopped = { settle(it) })
}
