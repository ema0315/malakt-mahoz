package app.malakt.mobile

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.InputType
import android.view.GestureDetector
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.OverScroller
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFontFamilyResolver
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.viewinterop.AndroidView
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.roundToInt
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

private const val BOLD = 1
private const val ITALIC = 2
private const val UNDERLINE = 4
private const val STRIKE = 8
private const val OPAQUE = 0xff shl 24
private const val BOTTOM = -1
private const val MARKED = 0x590a84ff
private const val HANDLE = 0xff0a84ff.toInt()
private val BAR = hex("1b1e25")
private val KEY = hex("2c303a")
private val KEY_DOWN = hex("414654")

class Piece(val x: Int, val width: Int, val text: String, val ink: Int, val paper: Int, val style: Int)

class Cursor(val x: Int, val y: Int, val shape: String)

data class GridSpot(val line: Int, val col: Int) : Comparable<GridSpot> {
    override fun compareTo(other: GridSpot) = compareValuesBy(this, other, GridSpot::line, GridSpot::col)
}

data class GridRange(val from: GridSpot, val to: GridSpot)

class Sheet {
    var keep: IntRange? = null
    var broke: () -> Unit = {}
    var cols = 0
        private set
    var rows = 0
        private set
    var back = 0
        private set
    var history = 0
        private set
    var lost = 0
        private set
    var cursor: Cursor? = null
        private set
    var inputAt: Cursor? = null
        private set
    private var width = 0
    val cursorWidth: Int get() {
        if (width in 1..2) return width
        val at = cursor ?: return 1
        val piece = line(first + at.y)?.firstOrNull { it.x == at.x }
        return if (piece?.width == 2 && piece.text.any { it.code >= 128 }) 2 else 1
    }
    private var lines = emptyList<List<Piece>>()
    private val passed = HashMap<Int, List<Piece>>()
    var stamp by mutableIntStateOf(0)
        private set

    val empty get() = lines.isEmpty()
    val first get() = lost + history - back
    val place get() = if (back == 0) BOTTOM else first

    fun wipe() {
        broke()
        lines = emptyList()
        passed.clear()
        cursor = null
        inputAt = null
        width = 0
        back = 0
        history = 0
        lost = 0
        stamp++
    }

    fun take(news: JSONObject) {
        val end = lost + history
        lines.forEachIndexed { y, line -> if (first + y < end || keep?.contains(first + y) == true) passed[first + y] = line }
        val wide = news.optInt("cols")
        if (news.optInt("lost") + news.optInt("history") < end || wide != cols) {
            passed.clear()
            if (cols != 0) broke()
        } else if (news.optInt("back") == 0) passed.keys.retainAll { keep?.contains(it) == true }
        cols = wide
        rows = news.optInt("rows")
        back = news.optInt("back")
        history = news.optInt("history")
        lost = news.optInt("lost")
        cursor = news.optJSONArray("cursor")?.let { Cursor(it.optInt(0), it.optInt(1), it.optString(2)) }
        inputAt = news.optJSONArray("inputAt")?.let { Cursor(it.optInt(0), it.optInt(1), "") } ?: cursor
        width = news.optInt("cursorWidth")
        val next = List(rows + news.optInt("more")) { lines.getOrElse(it) { emptyList() } }.toMutableList()
        val changed = news.optJSONArray("lines") ?: JSONArray()
        for (at in 0 until changed.length()) {
            val line = changed.getJSONArray(at)
            val y = line.getInt(0)
            if (y in next.indices) next[y] = pieces(line.getJSONArray(1))
        }
        lines = next
        stamp++
    }

    private fun pieces(line: JSONArray) = List(line.length()) { at ->
        val piece = line.getJSONArray(at)
        Piece(piece.getInt(0), piece.getInt(1), piece.getString(2), piece.getInt(3) or OPAQUE, piece.getInt(4) or OPAQUE, piece.getInt(5))
    }

    private fun ask(what: String, low: Int, high: Int, vararg entries: Pair<String, Any?>): JSONObject {
        val sent = (low..maxOf(low, high)).map { at -> line(at).orEmpty().map { listOf(it.x, it.width, it.text, it.style) } }
        return JSONObject(Main.call("", json("select" to what, "lines" to sent, *entries).toString()))
    }

    private fun range(reply: JSONObject, low: Int): GridRange? {
        val from = reply.optJSONArray("from") ?: return null
        val to = reply.optJSONArray("to") ?: return null
        return GridRange(GridSpot(low + from.getInt(0), from.getInt(1)), GridSpot(low + to.getInt(0), to.getInt(1)))
    }

    fun word(at: GridSpot): GridRange? {
        val low = maxOf(0, at.line - 50)
        return range(ask("word", low, at.line + 50, "at" to listOf(at.line - low, at.col)), low)
    }

    fun all() = range(ask("all", first, first + rows - 1), first)

    fun text(mark: GridRange): String {
        val low = mark.from.line
        return ask("text", low, mark.to.line, "from" to listOf(0, mark.from.col), "to" to listOf(mark.to.line - low, mark.to.col)).optString("text")
    }

    fun line(at: Int): List<Piece>? = lines.getOrNull(at - first) ?: passed[at]

    fun text() = lines.take(rows).joinToString("\n") { line ->
        buildString {
            var x = 0
            for (piece in line) {
                repeat(piece.x - x) { append(' ') }
                append(piece.text)
                x = piece.x + piece.width
            }
        }.trimEnd()
    }.trimEnd()
}

abstract class GridPane(id: String = UUID.randomUUID().toString()) : Pane(id) {
    val sheet = Sheet()
    var ctrl by mutableStateOf(false)
    var grid by mutableStateOf<Pair<Int, Int>?>(null)
    private var picked by mutableStateOf<GridRange?>(null)
    var mark: GridRange?
        get() = picked
        set(value) {
            picked = value
            sheet.keep = value?.let { it.from.line..it.to.line }
            marked()
        }
    var barAt by mutableStateOf<Float?>(null)
    var marked: () -> Unit = {}
    var bottom: () -> Unit = {}

    init {
        sheet.broke = { mark = null }
    }

    protected abstract fun push(what: String, vararg entries: Pair<String, Any?>)

    fun type(text: String) {
        if (text.isEmpty()) return
        mark = null
        bottom()
        val keys = if (ctrl) ctrlKeys(text) else null
        if (keys != null) return keys.forEach(::press)
        push("type", "text" to text)
    }

    fun press(key: String) {
        mark = null
        bottom()
        push("press", "keys" to listOf(if (ctrl && "ctrl+" !in key) "ctrl+$key" else key))
    }

    fun paste(text: String) {
        if (text.isEmpty()) return
        mark = null
        bottom()
        push("paste", "text" to text)
    }

    fun click(col: Int, row: Int) = push("click", "col" to col, "row" to row)

    fun scroll(line: Int) = push("scroll", "line" to line.takeIf { it >= 0 })

    fun fit() {
        val (cols, rows) = grid ?: return
        push("fit", "cols" to cols, "rows" to rows)
    }

}

class Far(private val m: Mobile, val pc: String, terminal: Long? = null, name: String = "", val shell: String = "", id: String = UUID.randomUUID().toString()) : GridPane(id) {
    val link = Link(m, pc)
    var terminal by mutableStateOf(terminal)
        private set
    private var called by mutableStateOf(name)
    private var known by mutableStateOf(terminal != null)
    var gone by mutableStateOf(false)
        private set
    var fault by mutableStateOf("")
        private set
    private var opening = false

    override val icon get() = "monitor"
    override val busy get() = !gone && fault.isEmpty() && (link.state != "refused" && link.state != "open" || terminal == null)
    override val title get() = row?.text("name") ?: called.ifEmpty { m.remote.name(pc) }
    val row get() = link.terminals?.firstOrNull { it.optLong("id") == terminal }
    val exited get() = row?.optBoolean("exited") == true

    override fun more() = Far(m, pc, shell = shell)
    override val lasts get() = terminal != null

    suspend fun follow() {
        val id = terminal
        try {
            link.follow(id, {
                val (cols, rows) = snapshotFlow { grid }.filterNotNull().first()
                if (id != null) m.remote.show(this, id, cols, rows)
            }, sheet::take)
        } finally { if (id != null) m.remote.hide(this, id) }
    }

    fun check() {
        val rows = link.terminals ?: return
        val id = terminal ?: return
        val here = rows.firstOrNull { it.optLong("id") == id }
        if (here != null) {
            known = true
            called = here.text("name")
        } else if (known) drop()
    }

    private fun drop() {
        terminal = null
        gone = true
        sheet.wipe()
    }

    fun open() {
        if (opening || !link.ready) return
        opening = true
        fault = ""
        gone = false
        m.scope.launch {
            try {
                val (cols, rows) = snapshotFlow { grid }.filterNotNull().first()
                val made = link.ask("open", "shell" to shell.ifEmpty { null }, "cols" to cols, "rows" to rows)
                known = false
                terminal = made.getLong("terminal")
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: tr("ターミナルを開けませんでした") }
            finally { opening = false }
        }
    }

    override fun push(what: String, vararg entries: Pair<String, Any?>) {
        val id = terminal ?: return
        if (what == "type" || what == "press") m.layers.closeMenus()
        m.remote.push(pc, what, "terminal" to id, *entries)
    }

    fun restart() = push("restart")

    fun end() = push("end")

    suspend fun finish() = coroutineScope {
        val id = terminal ?: return@coroutineScope
        val way = Link(m, pc)
        val holding = launch { way.follow() }
        try {
            withTimeoutOrNull(20_000) { snapshotFlow { way.ready && way.terminals != null || way.state == "refused" }.first { it } }
            val rows = way.terminals.takeIf { way.ready }
            checkNotNull(rows) { way.error.ifEmpty { tr("PC に接続できませんでした") } }
            if (rows.any { it.optLong("id") == id }) way.ask("end", "terminal" to id)
        } finally { holding.cancel() }
    }
}

private fun named(event: KeyEvent): String? = when (event.keyCode) {
    KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> "enter"
    KeyEvent.KEYCODE_DEL -> "backspace"
    KeyEvent.KEYCODE_FORWARD_DEL -> "delete"
    KeyEvent.KEYCODE_TAB -> "tab"
    KeyEvent.KEYCODE_ESCAPE -> "escape"
    KeyEvent.KEYCODE_DPAD_UP -> "up"
    KeyEvent.KEYCODE_DPAD_DOWN -> "down"
    KeyEvent.KEYCODE_DPAD_LEFT -> "left"
    KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
    KeyEvent.KEYCODE_MOVE_HOME -> "home"
    KeyEvent.KEYCODE_MOVE_END -> "end"
    KeyEvent.KEYCODE_PAGE_UP -> "pageup"
    KeyEvent.KEYCODE_PAGE_DOWN -> "pagedown"
    KeyEvent.KEYCODE_INSERT -> "insert"
    in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "f${event.keyCode - KeyEvent.KEYCODE_F1 + 1}"
    else -> null
}

private fun letterKey(text: String) = if (text == " ") "space" else text.lowercase()

private val VOWELS = mapOf('あ' to 'a', 'い' to 'i', 'う' to 'u', 'え' to 'e', 'お' to 'o', '\u3000' to ' ')

fun ctrlKeys(text: String): List<String>? {
    val plain = text.map { if (it in '\uFF01'..'\uFF5E') it - 0xFEE0 else VOWELS[it] ?: it }
    return if (plain.all { it in ' '..'~' }) plain.map { letterKey(it.toString()) } else null
}

object TerminalZoom {
    const val KEY = "terminal-zoom"
    private fun prefs(context: Context) = context.getSharedPreferences("profiles", 0)
    fun kept(context: Context) = prefs(context).getFloat(KEY, 1f)
    fun keep(context: Context, value: Float) = prefs(context).edit().putFloat(KEY, value).apply()
}

private class Pinch(val span: Float, val zoom: Float, val col: Float, val line: Float)

private class GridView(context: Context, private val pane: GridPane, private val menu: (Rect) -> Unit, private val offer: (Rect) -> Unit) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private var cell = 1f
    private var high = 1f
    private var plain = 1f
    private var stillWide = 1f
    private var stillHigh = 1f
    private var zoom = TerminalZoom.kept(context)
    private var pinching = false
    private var pinch: Pinch? = null
    private var rise = 0f
    private var pad = 0f
    private var top = 0f
    private var left = 0f
    private var following = true
    private var panned = false
    private var sunk = false
    private var asked = BOTTOM
    private var gone = 0
    private var drift = 0f
    private var across = false
    private var stopping = false
    private var composing = ""
    private var held: Boolean? = null
    private var asking: Rect? = null
    private var shiftX = 0f
    private var shiftY = 0f
    private val scroller = OverScroller(context)
    private val ink = INK.toArgb()
    private val paper = PAPER.toArgb()

    private val sheet get() = pane.sheet
    private val tall get() = height - pad
    private val wide get() = width - 2 * pad
    private val spare get() = sheet.rows * high - tall
    private val lowest get() = if (zoom < 1f) maxOf(spare, -sheet.rows * high) else maxOf(0f, spare)
    private val farthest get() = maxOf(0f, sheet.history * high + lowest)
    private val widest get() = maxOf(0f, sheet.cols * cell - wide)

    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(event: MotionEvent): Boolean {
            stopping = !scroller.isFinished
            scroller.forceFinished(true)
            return true
        }

        override fun onSingleTapUp(event: MotionEvent): Boolean {
            val at = cellAt(event.x, event.y)
            val mark = pane.mark
            asking = if (mark == null && !stopping && isFocused && atCursor(event.x, event.y)) spot(event) else null
            if (mark == null) {
                if (!stopping) click(event.x, event.y)
            } else if (at < mark.from || mark.to < at) pane.mark = null
            type()
            return true
        }

        override fun onSingleTapConfirmed(event: MotionEvent): Boolean {
            asking?.let(offer)
            return true
        }

        override fun onLongPress(event: MotionEvent) {
            if (handleNear(event.x, event.y) != null) return
            performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            menu(spot(event))
        }

        override fun onDoubleTapEvent(event: MotionEvent): Boolean {
            val brief = event.eventTime - event.downTime < ViewConfiguration.getLongPressTimeout()
            if (event.actionMasked == MotionEvent.ACTION_UP && brief) select(event)
            return true
        }

        override fun onScroll(first: MotionEvent?, now: MotionEvent, x: Float, y: Float): Boolean {
            parent.requestDisallowInterceptTouchEvent(true)
            if (abs(x) > abs(y)) wander(left + x, top) else wander(left, top + y)
            return true
        }

        override fun onFling(first: MotionEvent?, now: MotionEvent, x: Float, y: Float): Boolean {
            across = abs(x) > abs(y)
            drift = 0f
            scroller.fling(left.toInt(), top.toInt(), if (across) -x.toInt() else 0, if (across) 0 else -y.toInt(), 0, widest.toInt(), 0, ceil(farthest).toInt())
            postInvalidateOnAnimation()
            return true
        }
    })

    private fun click(x: Float, y: Float) {
        val col = floor((x + left - pad) / cell).toInt()
        val row = floor((y + top - pad / 2) / high).toInt() - sheet.history
        if (col in 0 until sheet.cols && row in 0 until sheet.rows) pane.click(col, row)
    }

    private fun atCursor(x: Float, y: Float): Boolean {
        val at = sheet.inputAt ?: return false
        val near = resources.displayMetrics.density * 22
        val across = pad + at.x * cell - left + cell / 2
        val down = pad / 2 + (sheet.history - sheet.back + at.y) * high - top + high / 2
        return abs(x - across) <= near && abs(y - down) <= near
    }

    private fun spot(event: MotionEvent): Rect {
        val at = IntArray(2)
        getLocationInWindow(at)
        return Rect(at[0] + event.x, at[1] + event.y, at[0] + event.x, at[1] + event.y)
    }

    private fun cellAt(x: Float, y: Float): GridSpot {
        val line = maxOf(0, floor((y - pad / 2 + top) / high).toInt())
        val col = floor((x - pad + left) / cell).toInt().coerceIn(0, maxOf(0, sheet.cols - 1))
        return GridSpot(sheet.lost + line, col)
    }

    private fun cornerX(col: Int) = pad + col * cell - left
    private fun cornerY(line: Int) = pad / 2 + (line - sheet.lost) * high - top
    fun middle(at: GridSpot) = cornerX(at.col) + cell / 2 to cornerY(at.line) + high / 2

    private fun handleNear(x: Float, y: Float): Boolean? {
        val mark = pane.mark ?: return null
        val dot = resources.displayMetrics.density * 6
        val first = hypot(x - cornerX(mark.from.col), y - (cornerY(mark.from.line) - dot))
        val second = hypot(x - cornerX(mark.to.col + 1), y - (cornerY(mark.to.line) + high + dot))
        return if (minOf(first, second) < dot * 5) first <= second else null
    }

    private fun select(event: MotionEvent) {
        val found = sheet.word(cellAt(event.x, event.y))
        pane.mark = found
        if (found == null) offer(spot(event))
    }

    private fun placeBar() {
        val mark = pane.mark
        val next = if (mark == null || held != null) null else {
            val bar = resources.displayMetrics.density * 52
            val above = cornerY(mark.from.line) - bar - resources.displayMetrics.density * 14
            val below = cornerY(mark.to.line) + high + resources.displayMetrics.density * 20
            (if (above >= 0) above else below).coerceIn(0f, maxOf(0f, height - bar))
        }
        if (pane.barAt != next) post { pane.barAt = next }
    }

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        pane.bottom = ::follow
        pane.marked = ::invalidate
    }

    fun dress(face: Typeface, size: Float, side: Float) {
        if (paint.typeface == face && plain == size && pad == side) return
        paint.typeface = face
        plain = size
        pad = side
        paint.textSize = plain
        stillWide = paint.measureText("0")
        stillHigh = ceil(paint.fontMetrics.descent - paint.fontMetrics.ascent)
        resize()
        measureGrid()
        invalidate()
    }

    private fun resize() {
        paint.textSize = plain * zoom
        cell = paint.measureText("0")
        high = ceil(paint.fontMetrics.descent - paint.fontMetrics.ascent)
        rise = -paint.fontMetrics.ascent
    }

    private fun measureGrid() {
        if (width == 0 || height == 0) return
        pane.grid = maxOf(2, floor(wide / stillWide).toInt()) to maxOf(1, floor(tall / stillHigh).toInt())
    }

    private fun span(event: MotionEvent) = maxOf(1f, hypot(event.getX(0) - event.getX(1), event.getY(0) - event.getY(1)))

    private fun startPinch(event: MotionEvent) {
        if (!pinching) MotionEvent.obtain(event).let {
            it.action = MotionEvent.ACTION_CANCEL
            gestures.onTouchEvent(it)
            it.recycle()
        }
        pinching = true
        held = null
        following = false
        scroller.forceFinished(true)
        parent.requestDisallowInterceptTouchEvent(true)
        val x = (event.getX(0) + event.getX(1)) / 2
        val y = (event.getY(0) + event.getY(1)) / 2
        pinch = Pinch(span(event), zoom, (x + left - pad) / cell, (y + top - pad / 2) / high)
    }

    private fun stretch(event: MotionEvent) {
        val from = pinch ?: return
        val whole = if (sheet.cols > 0) wide / (sheet.cols * stillWide) else 1f
        zoom = (from.zoom * span(event) / from.span).coerceIn(minOf(.5f, whole, from.zoom), maxOf(3f, from.zoom))
        resize()
        val x = (event.getX(0) + event.getX(1)) / 2
        val y = (event.getY(0) + event.getY(1)) / 2
        left = (from.col * cell + pad - x).coerceIn(0f, widest)
        top = (from.line * high + pad / 2 - y).coerceIn(0f, farthest)
        request()
        invalidate()
    }

    private fun endPinch() {
        pinching = false
        pinch = null
        TerminalZoom.keep(context, zoom)
        panned = widest > 0
        following = top >= farthest - .5f
        sunk = following
        renew()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        measureGrid()
        renew()
    }

    fun renew() {
        val moved = (sheet.lost - gone) * high
        gone = sheet.lost
        asked = sheet.place
        if (!following && moved > 0) {
            top -= moved
            drift -= moved
        }
        if (following && !pinching) settle() else move(left, top)
        invalidate()
    }

    private fun settle() {
        if (width == 0 || height == 0) return
        val at = sheet.inputAt
        val over = maxOf(0f, spare)
        val seen = if (spare < 0) lowest else if (at == null || sunk) over else ((at.y + 1) * high - tall).coerceIn(0f, over)
        top = sheet.history * high + seen
        val x = (at?.x ?: 0) * cell
        left = if (panned) left.coerceIn(0f, widest) else left.coerceIn(minOf(widest, maxOf(0f, x + 2 * cell - wide)), minOf(widest, x))
        request()
    }

    private fun follow() {
        scroller.forceFinished(true)
        following = true
        panned = false
        sunk = false
        asked = BOTTOM
        settle()
        invalidate()
    }

    private fun move(x: Float, y: Float) {
        left = x.coerceIn(0f, widest)
        top = y.coerceIn(0f, farthest)
        following = top >= farthest - .5f
        request()
        invalidate()
    }

    private fun wander(x: Float, y: Float) {
        val before = top
        val followed = following
        if (x != left) panned = true
        move(x, y)
        if (top == before) following = followed else sunk = following
    }

    private fun request() {
        val back = ceil((sheet.history * high - top) / high - .01f).toInt().coerceIn(0, sheet.history)
        val line = if (back == 0) BOTTOM else sheet.lost + sheet.history - back
        if (line == asked) return
        asked = line
        pane.scroll(line)
    }

    override fun computeScroll() {
        if (!scroller.computeScrollOffset()) return
        if (across) wander(scroller.currX.toFloat(), top) else wander(left, scroller.currY + drift)
        postInvalidateOnAnimation()
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_POINTER_DOWN && event.pointerCount == 2) {
            startPinch(event)
            return true
        }
        if (pinching) {
            when (event.actionMasked) {
                MotionEvent.ACTION_MOVE -> if (event.pointerCount > 1) stretch(event)
                MotionEvent.ACTION_POINTER_UP -> pinch = null
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> endPinch()
            }
            return true
        }
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            held = handleNear(event.x, event.y)
            val mark = pane.mark
            val start = held
            if (start != null && mark != null) {
                val (x, y) = middle(if (start) mark.from else mark.to)
                shiftX = x - event.x
                shiftY = y - event.y
                scroller.forceFinished(true)
                parent.requestDisallowInterceptTouchEvent(true)
                invalidate()
                return true
            }
        }
        val start = held ?: return gestures.onTouchEvent(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_MOVE -> pane.mark?.let { mark ->
                val next = cellAt(event.x + shiftX, event.y + shiftY)
                val still = if (start) mark.to else mark.from
                if (next != still) held = next < still
                pane.mark = GridRange(minOf(next, still), maxOf(next, still))
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                held = null
                invalidate()
            }
        }
        return true
    }

    private fun type() {
        requestFocus()
        context.getSystemService(InputMethodManager::class.java).showSoftInput(this, 0)
    }

    override fun onFocusChanged(on: Boolean, direction: Int, from: android.graphics.Rect?) {
        super.onFocusChanged(on, direction, from)
        if (!on) context.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(windowToken, 0)
        composing = ""
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(paper)
        val first = floor(top / high).toInt()
        for (at in first..first + ceil(tall / high).toInt()) {
            val y = pad / 2 + at * high - top
            sheet.line(sheet.lost + at)?.forEach { piece(canvas, it, y) }
        }
        (if (composing.isNotEmpty()) sheet.inputAt else sheet.cursor)?.let { at ->
            val x = pad + at.x * cell - left
            val y = pad / 2 + (sheet.history - sheet.back + at.y) * high - top
            if (composing.isNotEmpty()) compose(canvas, x, y) else cursor(canvas, at, x, y)
        }
        pane.mark?.let { marking(canvas, it) }
        placeBar()
    }

    private fun marking(canvas: Canvas, mark: GridRange) {
        paint.color = MARKED
        for (line in mark.from.line..mark.to.line) {
            val from = if (line == mark.from.line) mark.from.col else 0
            val to = if (line == mark.to.line) mark.to.col + 1 else sheet.cols
            canvas.drawRect(cornerX(from), cornerY(line), cornerX(to), cornerY(line) + high, paint)
        }
        paint.color = HANDLE
        val dot = resources.displayMetrics.density * 6
        val startX = cornerX(mark.from.col)
        val startY = cornerY(mark.from.line)
        val endX = cornerX(mark.to.col + 1)
        val endY = cornerY(mark.to.line)
        canvas.drawRect(startX - 2, startY, startX + 2, startY + high, paint)
        canvas.drawCircle(startX, startY - dot, dot, paint)
        canvas.drawRect(endX - 2, endY, endX + 2, endY + high, paint)
        canvas.drawCircle(endX, endY + high + dot, dot, paint)
    }

    private fun piece(canvas: Canvas, piece: Piece, y: Float) {
        val x = pad + piece.x * cell - left
        val end = x + piece.width * cell
        if (piece.paper != paper) {
            paint.color = piece.paper
            canvas.drawRect(x, y, end, y + high, paint)
        }
        write(canvas, piece, x, y, piece.ink)
        paint.strokeWidth = maxOf(1f, high / 16)
        if (piece.style and UNDERLINE != 0) canvas.drawLine(x, y + rise + 2 * paint.strokeWidth, end, y + rise + 2 * paint.strokeWidth, paint)
        if (piece.style and STRIKE != 0) canvas.drawLine(x, y + high * .55f, end, y + high * .55f, paint)
    }

    private fun write(canvas: Canvas, piece: Piece, x: Float, y: Float, color: Int) {
        paint.color = color
        paint.isFakeBoldText = piece.style and BOLD != 0
        paint.textSkewX = if (piece.style and ITALIC != 0) -.2f else 0f
        canvas.drawText(piece.text, x, y + rise, paint)
        paint.isFakeBoldText = false
        paint.textSkewX = 0f
    }

    private fun cursor(canvas: Canvas, at: Cursor, x: Float, y: Float) {
        val under = sheet.line(sheet.first + at.y)?.firstOrNull { at.x >= it.x && at.x < it.x + it.width }
        val broad = sheet.cursorWidth * cell
        paint.color = ink
        if (!isFocused) {
            paint.style = Paint.Style.STROKE
            paint.strokeWidth = maxOf(1f, high / 16)
            canvas.drawRect(x, y, x + broad, y + high, paint)
            paint.style = Paint.Style.FILL
            return
        }
        when (at.shape) {
            "beam" -> canvas.drawRect(x, y, x + maxOf(2f, cell / 6), y + high, paint)
            "underline" -> canvas.drawRect(x, y + high - maxOf(2f, high / 10), x + broad, y + high, paint)
            else -> {
                canvas.drawRect(x, y, x + broad, y + high, paint)
                if (under == null) return
                canvas.save()
                canvas.clipRect(x, y, x + broad, y + high)
                write(canvas, under, pad + under.x * cell - left, y, paper)
                canvas.restore()
            }
        }
    }

    private fun compose(canvas: Canvas, x: Float, y: Float) {
        val long = paint.measureText(composing)
        val from = minOf(x, maxOf(pad, width - pad - long))
        paint.color = KEY.toArgb()
        canvas.drawRect(from, y, from + long, y + high, paint)
        paint.color = ink
        canvas.drawText(composing, from, y + rise, paint)
        canvas.drawRect(from, y + high - maxOf(1f, high / 16), from + long, y + high, paint)
    }

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(info: EditorInfo): InputConnection {
        info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        info.imeOptions = EditorInfo.IME_ACTION_NONE or EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        return Typing()
    }

    private inner class Typing : BaseInputConnection(this, true) {
        private fun show(text: String) {
            composing = text
            invalidate()
        }

        private fun send(text: String) {
            show("")
            editable?.clear()
            pane.type(text)
        }

        override fun setComposingText(text: CharSequence, at: Int): Boolean {
            if (pane.ctrl && ctrlKeys(text.toString()) != null) {
                send(text.toString())
                context.getSystemService(InputMethodManager::class.java).restartInput(this@GridView)
                return true
            }
            super.setComposingText(text, at)
            show(text.toString())
            return true
        }

        override fun commitText(text: CharSequence, at: Int): Boolean {
            send(text.toString())
            return true
        }

        override fun finishComposingText(): Boolean {
            if (composing.isNotEmpty()) send(composing)
            return super.finishComposingText()
        }

        override fun deleteSurroundingText(before: Int, after: Int): Boolean {
            if (composing.isNotEmpty()) return super.deleteSurroundingText(before, after)
            repeat(before) { pane.press("backspace") }
            repeat(after) { pane.press("delete") }
            return true
        }

        override fun deleteSurroundingTextInCodePoints(before: Int, after: Int) = deleteSurroundingText(before, after)

        override fun performEditorAction(action: Int): Boolean {
            pane.press("enter")
            return true
        }
    }

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        val name = named(event)
        val letter = event.getUnicodeChar(event.metaState and (KeyEvent.META_CTRL_MASK or KeyEvent.META_ALT_MASK or KeyEvent.META_META_MASK).inv())
        if (name == null && letter <= 0) return super.onKeyDown(code, event)
        val held = listOfNotNull("ctrl".takeIf { event.isCtrlPressed }, "alt".takeIf { event.isAltPressed }, "shift".takeIf { event.isShiftPressed && name != null })
        when {
            name != null -> pane.press((held + name).joinToString("+"))
            held.isNotEmpty() -> pane.press((held + letterKey(String(Character.toChars(letter)))).joinToString("+"))
            else -> pane.type(String(Character.toChars(letter)))
        }
        return true
    }
}

@Composable
fun FarView(m: Mobile, pane: Far, menu: (Rect) -> Unit, lowest: Boolean, modifier: Modifier) {
    val link = pane.link
    LaunchedEffect(pane, pane.terminal) { pane.follow() }
    LaunchedEffect(pane, link.terminals) { pane.check() }
    LaunchedEffect(pane, link.ready, pane.terminal) { if (link.ready && pane.terminal == null && !pane.gone && pane.fault.isEmpty()) pane.open() }
    GridPage(m, pane, menu, lowest, modifier)
}

@Composable
fun GridPage(m: Mobile, pane: GridPane, menu: (Rect) -> Unit, lowest: Boolean, modifier: Modifier) {
    val foot = if (lowest) Modifier.foot() else Modifier
    val face = LocalFontFamilyResolver.current.resolve(Look.mono).value as Typeface
    val density = LocalDensity.current
    val size = with(density) { rem(SHELL).toPx() }
    val side = with(density) { u(12).toPx() }
    val offer = { at: Rect ->
        if (pane !is Far || pane.terminal != null) m.layers.menu(at, listOf(Choice(tr("貼り付け"), "clipboard-paste") { pane.paste(m.clipboard()) }), Corner.Free)
    }
    LaunchedEffect(pane, pane.grid) {
        delay(120)
        pane.fit()
    }
    DisposableEffect(pane) { onDispose { pane.bottom = {} } }
    Column(modifier.background(PAPER)) {
        Box(Modifier.fillMaxWidth().weight(1f)) {
            AndroidView(
                { GridView(it, pane, menu, offer) },
                Modifier.fillMaxSize().clipToBounds().testTag("pc-screen").semantics {
                    contentDescription = tr("PC の画面")
                    pane.sheet.stamp
                    text = AnnotatedString(pane.sheet.text())
                },
            ) {
                pane.sheet.stamp
                it.dress(face, size, side)
                it.renew()
            }
            Picking(m, pane)
            if (pane is Far) Waiting(m, pane)
        }
        if (pane is Far && pane.exited) Line(Modifier.fillMaxWidth().background(BAR).then(foot).padding(horizontal = s(3), vertical = s(1.5f)).testTag("pc-exited")) {
            Txt(tr("終了しました"), Modifier.weight(1f), color = DIM, lines = 1)
            Btn(tr("再起動"), "rotate-cw", size = Big.S, tag = "pc-restart") { pane.restart() }
        } else Keys(m, pane, foot)
    }
}

@Composable
private fun BoxScope.Picking(m: Mobile, pane: GridPane) {
    val at = pane.barAt ?: return
    val mark = pane.mark ?: return
    Row(
        Modifier.align(Alignment.TopCenter).offset { IntOffset(0, at.roundToInt()) }.panel(C.popover, C.border, Round.lg).padding(s(1)),
        Arrangement.spacedBy(s(1)),
    ) {
        Btn(tr("コピー"), "copy", fill = Fill.Ghost, size = Big.S, tag = "pick:copy") {
            m.copy(pane.sheet.text(mark), tr("コピーしました"))
            pane.mark = null
        }
        Btn(tr("すべて選択"), fill = Fill.Ghost, size = Big.S, tag = "pick:all") { pane.mark = pane.sheet.all() }
        Btn(tr("貼り付け"), "clipboard-paste", fill = Fill.Ghost, size = Big.S, tag = "pick:paste") { pane.paste(m.clipboard()) }
    }
}

@Composable
private fun BoxScope.Waiting(m: Mobile, pane: Far) {
    val link = pane.link
    val name = m.remote.name(pane.pc)
    val joined = link.state == "open"
    if (joined && pane.terminal != null) return
    if (!joined && link.state != "refused" && !pane.sheet.empty) return Line(
        Modifier.align(Alignment.TopEnd).padding(s(2)).clip(RoundedCornerShape(Round.md)).background(BAR).padding(horizontal = s(2), vertical = s(1)).testTag("pc-waiting"), s(1),
    ) {
        Spinner(rem(.75f), DIM)
        Txt(tr("接続待ち"), size = Size.XS, color = DIM, lines = 1)
    }
    Column(
        Modifier.fillMaxSize().background(PAPER).padding(s(5)).testTag("pc-waiting"), Arrangement.spacedBy(s(3), Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        @Composable fun Said(icon: String, text: String) {
            Icon(icon, size = rem(1.75f), tint = DIM)
            Txt(text, color = INK, align = TextAlign.Center)
        }
        when {
            link.state == "refused" -> Said("link-2-off", tr("{name} に登録されていません", "name" to name))
            !joined -> {
                Spinner(rem(1.25f), DIM)
                Txt(tr("{name} に接続しています", "name" to name), color = INK, align = TextAlign.Center)
                if (link.error.isNotEmpty()) Txt(link.error, size = Size.XS, color = DIM, align = TextAlign.Center)
            }
            pane.gone -> {
                Said("terminal", tr("終了しました"))
                Btn(tr("新しいターミナル"), "plus", tag = "pc-new") { pane.open() }
            }
            pane.fault.isNotEmpty() -> {
                Said("circle-alert", pane.fault)
                Btn(tr("再試行"), "refresh-cw", tag = "pc-retry") { pane.open() }
            }
            else -> Spinner(rem(1.25f), DIM)
        }
    }
}

@Composable
private fun Keys(m: Mobile, pane: GridPane, foot: Modifier) = Snug {
    Row(Modifier.fillMaxWidth().background(BAR).then(foot).padding(s(1.5f)).testTag("pc-keys"), Arrangement.spacedBy(s(1))) {
        @Composable fun Cap(tag: String, tip: String, icon: String = "", on: Boolean = false, repeats: Boolean = false, run: () -> Unit) = Box(
            Modifier.weight(1f).height(TOUCH).key("key:$tag", if (icon.isEmpty()) "" else tip, if (on) C.primary else KEY, KEY_DOWN, repeats, run),
            Alignment.Center,
        ) {
            val color = if (on) C.primaryText else INK
            if (icon.isEmpty()) Txt(tip, size = Size.XS, color = color, lines = 1) else Icon(icon, size = grip(rem(.875f)), tint = color)
        }
        Cap("escape", "Esc") { pane.press("escape") }
        Cap("tab", "Tab") { pane.press("tab") }
        Cap("ctrl", "Ctrl", on = pane.ctrl) { pane.ctrl = !pane.ctrl }
        Cap("up", tr("上"), "arrow-up", repeats = true) { pane.press("up") }
        Cap("down", tr("下"), "arrow-down", repeats = true) { pane.press("down") }
        Cap("left", tr("左"), "arrow-left", repeats = true) { pane.press("left") }
        Cap("right", tr("右"), "arrow-right", repeats = true) { pane.press("right") }
        Cap("break", "^C") { pane.press("ctrl+c") }
        Cap("paste", tr("貼り付け"), "clipboard-paste") { pane.paste(m.clipboard()) }
    }
}
