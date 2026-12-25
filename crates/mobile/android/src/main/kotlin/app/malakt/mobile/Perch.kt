package app.malakt.mobile

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow

class Perch(private val m: Mobile, private val scroll: LazyListState) {
    private var chat = ""
    private var ended = true
    private var moving = false
    private var byHand = false
    private var rest: Rest? = null
    var away by mutableStateOf(false)
        private set
    private val key get() = "spot.${m.profile}.$chat"

    suspend fun follow(chat: String, running: Boolean) {
        val opened = chat != this.chat
        this.chat = chat
        val kept = m.prefs.getString(key, null)?.split(".")?.map { it.toInt() }
        if (opened && !running && kept != null) {
            ended = false
            move { scroll.scrollToItem(kept[0], kept[1]) }
            away = scroll.canScrollForward
            ended = !away
        } else end()
    }

    fun leave() {
        chat = ""
        away = false
    }

    suspend fun end() {
        ended = true
        away = false
        byHand = false
        move { scroll.scrollToItem(last, Int.MAX_VALUE / 2) }
        keep()
    }

    private val last get() = maxOf(0, scroll.layoutInfo.totalItemsCount - 1)

    private suspend fun move(to: suspend () -> Unit) {
        moving = true
        try { to() } finally { moving = false }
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
        return Rest(scroll.canScrollForward, scroll.layoutInfo.totalItemsCount, top?.index ?: 0, -(top?.offset ?: 0))
    }

    suspend fun pin() = snapshotFlow { laid() }.collect { now ->
        if (!now.more) rest = now
        else if (ended && !moving && !scroll.isScrollInProgress) {
            if (now.isAbove(rest)) {
                ended = false
                away = true
            } else scroll.requestScrollToItem(last, Int.MAX_VALUE / 2)
        }
    }
}

private data class Rest(val more: Boolean, val count: Int, val index: Int, val offset: Int) {
    fun isAbove(rest: Rest?) = rest != null && count == rest.count && compareValuesBy(this, rest, Rest::index, Rest::offset) < 0
}
