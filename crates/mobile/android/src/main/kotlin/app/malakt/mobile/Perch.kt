package app.malakt.mobile

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import kotlin.math.exp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

object Glide {
    fun step(left: Float, passed: Float): Float = if (left <= 1f) 1f else maxOf(left * (1 - exp(-minOf(passed, .034f) * 16)), 1f)
}

object Stick {
    fun lift(top: Int, height: Int, head: Int, gap: Int): Int = (gap - top).coerceIn(0, maxOf(0, height - head))
}

class Perch(private val m: Mobile, private val scroll: LazyListState) {
    private var chat = ""
    private var stood = ""
    private var ended = true
    private var moves = 0
    private val moving get() = moves > 0
    private var working = false
    private var later = 0
    private var byHand = false
    private var rest: Rest? = null
    var away by mutableStateOf(false)
        private set
    private val key get() = "spot.${m.profile}.$chat"

    private fun kept(chat: String) = m.prefs.getString("spot.${m.profile}.$chat", null)?.split(".")?.map { it.toInt() }

    fun stand(chat: String, running: Boolean, last: Int) {
        if (chat == stood) return
        stood = chat
        if (chat == this.chat) return
        val kept = if (running) null else kept(chat)
        scroll.requestScrollToItem(kept?.get(0) ?: last, kept?.get(1) ?: (Int.MAX_VALUE / 2))
    }

    suspend fun follow(chat: String, running: Boolean, working: Boolean, later: Int) {
        val opened = chat != this.chat
        val asked = working && !this.working || later > this.later
        this.working = working
        this.later = later
        this.chat = chat
        val kept = kept(chat)
        if (opened && !running && kept != null) {
            ended = false
            move { scroll.scrollToItem(kept[0], kept[1]) }
            away = scroll.canScrollForward
            ended = !away
        } else if (opened) end() else if (asked || ended) end(true)
    }

    fun leave() {
        chat = ""
        stood = ""
        away = false
    }

    suspend fun end(smooth: Boolean = false) {
        ended = true
        away = false
        byHand = false
        if (smooth) glide() else move { scroll.scrollToItem(last, Int.MAX_VALUE / 2) }
        keep()
    }

    private val last get() = maxOf(0, scroll.layoutInfo.totalItemsCount - 1)

    private suspend fun move(to: suspend () -> Unit) {
        moves++
        try { to() } finally { moves-- }
    }

    private suspend fun glide() = move {
        try {
            var before = withFrameNanos { it }
            if (left() > scroll.layoutInfo.viewportSize.height) scroll.scrollToItem(last, Int.MAX_VALUE / 2)
            else scroll.scroll {
                while (scroll.canScrollForward) {
                    val now = withFrameNanos { it }
                    scrollBy(if (Look.still) maxOf(left(), 1f) else Glide.step(left(), (now - before) / 1e9f))
                    before = now
                }
            }
        } catch (stopped: CancellationException) {
            currentCoroutineContext().ensureActive()
            byHand = true
        }
    }

    private fun left(): Float {
        val laid = scroll.layoutInfo
        val end = laid.visibleItemsInfo.lastOrNull() ?: return 0f
        val below = laid.totalItemsCount - 1 - end.index
        if (below > 5) return Float.MAX_VALUE
        return maxOf(0, end.offset + end.size + laid.afterContentPadding - laid.viewportEndOffset) + below * laid.viewportSize.height / 12f
    }

    private fun keep() {
        if (chat.isEmpty()) return
        val editor = m.prefs.edit()
        if (ended) editor.remove(key) else editor.putString(key, "${scroll.firstVisibleItemIndex}.${scroll.firstVisibleItemScrollOffset}")
        editor.apply()
    }

    suspend fun watch() = snapshotFlow { scroll.isScrollInProgress }.collect { going ->
        if (going) byHand = !moving
        if (going || !byHand || chat.isEmpty()) return@collect
        byHand = false
        ended = !scroll.canScrollForward
        away = !ended
        keep()
    }

    private fun laid(): Rest {
        val top = scroll.layoutInfo.visibleItemsInfo.firstOrNull()
        return Rest(scroll.canScrollForward, scroll.layoutInfo.totalItemsCount, top?.index ?: 0, -(top?.offset ?: 0), scroll.layoutInfo.viewportSize.height)
    }

    suspend fun pin() = snapshotFlow { laid() }.collect { now ->
        if (!now.more) rest = now
        else if (ended && !moving && !scroll.isScrollInProgress) {
            if (now.isAbove(rest)) {
                ended = false
                away = true
            } else if (rest?.high == now.high) glide()
            else scroll.requestScrollToItem(last, Int.MAX_VALUE / 2)
        }
    }
}

private data class Rest(val more: Boolean, val count: Int, val index: Int, val offset: Int, val high: Int) {
    fun isAbove(rest: Rest?) = rest != null && count == rest.count && compareValuesBy(this, rest, Rest::index, Rest::offset) < 0
}
