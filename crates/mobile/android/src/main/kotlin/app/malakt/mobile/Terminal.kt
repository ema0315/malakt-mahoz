package app.malakt.mobile

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size as Extent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

internal val PAPER = hex("0f1115")
internal val INK = hex("d4d7dd")
internal val DIM = hex("7d8590")
private val PROMPT = hex("7ee787")
private val FAULT = hex("ff7b72")
internal const val SHELL = 13f / 16
private val ansi = listOf(
    "484f58", "ff7b72", "7ee787", "e3b341", "79c0ff", "d2a8ff", "76e3ea", "d4d7dd",
    "7d8590", "ffa198", "aff5b4", "f2cc60", "a5d6ff", "e2c5ff", "b3f0ff", "ffffff",
).map(::hex)
private val escapes = Regex("\u001B(?:\\[([0-9;:?]*)[ -/]*([@-~])|\\][^\u0007\u001B]*(?:\u0007|\u001B\\\\)|[@-Z\\\\^_])")

private fun shade(index: Int): Color {
    if (index < 16) return ansi[index.coerceAtLeast(0)]
    if (index > 231) return (8 + (index - 232) * 10).let { Color(it, it, it) }
    val at = index - 16
    fun part(step: Int) = if (step == 0) 0 else 55 + step * 40
    return Color(part(at / 36), part(at / 6 % 6), part(at % 6))
}

private fun SpanStyle.apply(codes: List<Int>): SpanStyle {
    var style = this
    var at = 0
    while (at < codes.size) {
        when (val code = codes[at]) {
            0 -> style = SpanStyle()
            1 -> style = style.copy(fontWeight = FontWeight.Bold)
            22 -> style = style.copy(fontWeight = null)
            4 -> style = style.copy(textDecoration = TextDecoration.Underline)
            24 -> style = style.copy(textDecoration = null)
            in 30..37 -> style = style.copy(color = shade(code - 30))
            in 90..97 -> style = style.copy(color = shade(code - 82))
            39 -> style = style.copy(color = Color.Unspecified)
            in 40..47 -> style = style.copy(background = shade(code - 40))
            in 100..107 -> style = style.copy(background = shade(code - 92))
            49 -> style = style.copy(background = Color.Unspecified)
            38, 48 -> {
                var picked = Color.Unspecified
                if (codes.getOrNull(at + 1) == 5 && at + 2 < codes.size) {
                    picked = shade(codes[at + 2].coerceAtMost(255))
                    at += 2
                } else if (codes.getOrNull(at + 1) == 2 && at + 4 < codes.size) {
                    picked = Color(codes[at + 2].coerceAtMost(255), codes[at + 3].coerceAtMost(255), codes[at + 4].coerceAtMost(255))
                    at += 4
                }
                style = if (code == 38) style.copy(color = picked) else style.copy(background = picked)
            }
        }
        at++
    }
    return style
}

fun printed(text: String): List<AnnotatedString> {
    val whole = text.replace("\r\n", "\n").replace('\r', '\n')
    var pen = SpanStyle()
    var from = 0
    val made = buildAnnotatedString {
        fun put(until: Int) {
            pushStyle(pen)
            append(whole.substring(from, until))
            pop()
        }
        for (match in escapes.findAll(whole)) {
            put(match.range.first)
            from = match.range.last + 1
            if (match.groupValues[2] == "m") pen = pen.apply(match.groupValues[1].split(';', ':').map { it.toIntOrNull() ?: 0 })
        }
        put(whole.length)
    }
    val lines = mutableListOf<AnnotatedString>()
    var start = 0
    while (true) {
        val end = made.text.indexOf('\n', start)
        lines += made.subSequence(start, if (end < 0) made.length else end)
        if (end < 0) return lines
        start = end + 1
    }
}

private enum class Kind { Prompt, Plain, Fault }

private class Printout(val kind: Kind, val text: AnnotatedString)

abstract class Pane(val id: String = UUID.randomUUID().toString()) {
    var led = false
    var starter = false
    open val kind get() = "terminal"
    open val unused get() = false
    open fun shut() {}
    abstract val icon: String
    abstract val title: String
    abstract val busy: Boolean
    abstract fun more(): Pane
    abstract val lasts: Boolean
}

class Console(val task: String = "", override val title: String = "") : Pane() {
    override val icon get() = "terminal"
    val focus = FocusRequester()
    private val lines = mutableStateListOf<Printout>()
    val past = mutableStateListOf<String>()
    var input by mutableStateOf(TextFieldValue())
    override var busy by mutableStateOf(false)
        private set
    var running by mutableStateOf("")
        private set
    var columns = 0
    private var step = 0
    private var mark = 0

    override fun more() = Console()

    val empty get() = lines.isEmpty()
    override val unused get() = task.isEmpty() && empty && !busy && input.text.isEmpty()
    override val lasts get() = !unused
    val output get() = lines.joinToString("\n") { (if (it.kind == Kind.Prompt) "$ " else "") + it.text.text }

    private fun put(kind: Kind, text: String) {
        lines += printed(text).map { Printout(kind, it) }
    }

    private fun show(text: String) {
        lines.removeRange(mark, lines.size)
        if (text.isNotEmpty()) put(Kind.Plain, text)
    }

    fun wipe() {
        mark = 0
        lines.clear()
    }

    fun fill(text: String) {
        input = TextFieldValue(text, TextRange(text.length))
        runCatching { focus.requestFocus() }
    }

    fun recall(up: Boolean) {
        if (past.isEmpty()) return
        step = (step + if (up) 1 else -1).coerceIn(0, past.size)
        val text = if (step == 0) "" else past[past.size - step]
        input = TextFieldValue(text, TextRange(text.length))
    }

    fun run(m: Mobile, command: String, approved: Boolean = false) {
        val line = command.trim()
        if (busy || m.locked || line.isEmpty()) return
        val shell = line.startsWith("sh ")
        if (shell && !approved) {
            m.layers.confirm(tr("シェルで実行"), line.removePrefix("sh "), tr("今回だけ実行"), false) { run(m, line, true) }
            return
        }
        if (input.text.trim() == line) input = TextFieldValue()
        if (past.lastOrNull() != line) past += line
        step = 0
        if (line == "clear") return wipe()
        val target = m.profile
        val request = if (shell) native("shell", "line" to line.removePrefix("sh "), "task" to task.ifEmpty { null }) else native("console", "line" to line)
        val github = line.startsWith("gh ") || " | gh " in line
        put(Kind.Prompt, line)
        mark = lines.size
        busy = true
        if (github) running = UUID.randomUUID().toString()
        m.scope.launch {
            var seen = ""
            val follower = if (github) launch {
                m.github.follow(running) { text ->
                    if (text != seen) show(text)
                    seen = text
                }
            } else null
            try {
                val reply = m.send(if (github) request.with("values" to m.github.values() + mapOf("id" to running, "columns" to columns.toString())) else request, target)
                follower?.cancel()
                if (m.locked || m.profile != target) return@launch
                show(reply.text("output"))
                for (link in reply.strings("links")) m.browse(link)
                if (reply.optBoolean("changed")) m.load()
                if (reply.text("created").isNotEmpty()) m.arrange(reply.text("created"), false)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { if (m.profile == target) put(Kind.Fault, failure.message ?: tr("実行できませんでした")) }
            finally {
                follower?.cancel()
                busy = false
                running = ""
            }
        }
    }

    @Composable
    fun Paper(modifier: Modifier) {
        val state = rememberLazyListState()
        val row = u(20)
        val ink = style(SHELL).copy(fontFamily = Look.mono)
        val measurer = rememberTextMeasurer()
        val glyph = remember(ink, measurer) { measurer.measure("0000000000", ink).size.width / 10f }
        val edge = with(LocalDensity.current) { u(24).toPx() }
        LaunchedEffect(lines.size) { if (lines.isNotEmpty()) state.scrollToItem(lines.lastIndex) }
        Box(modifier.onSizeChanged { columns = ((it.width - edge) / glyph).toInt() }.pointerInput(this) { detectTapGestures { focus.requestFocus() } }.testTag("terminal-output").semantics { contentDescription = tr("出力") }) {
            SelectionContainer {
                LazyColumn(Modifier.fillMaxSize().fadingBar(state), state, PaddingValues(start = u(12), end = u(12), top = s(2))) {
                    itemsIndexed(lines) { _, line ->
                        val text = if (line.kind != Kind.Prompt) line.text else buildAnnotatedString {
                            pushStyle(SpanStyle(PROMPT))
                            append("$ ")
                            pop()
                            append(line.text)
                        }
                        BasicText(
                            text, Modifier.fillMaxWidth().heightIn(min = row),
                            style(SHELL, if (line.kind == Kind.Fault) FAULT else INK).copy(fontFamily = Look.mono),
                        )
                    }
                }
            }
        }
    }
}

class Web(id: String = UUID.randomUUID().toString()) : Pane(id) {
    private var browsing by mutableStateOf<Browsing?>(null)
    private var called by mutableStateOf("")
    private var told = ""
    private var later = ""
    var tab = 0L
        private set
    var moved: (String) -> Unit = {}
    override val kind get() = "browser"
    override val icon get() = "globe"
    override val title get() = browsing?.title.orEmpty().ifEmpty { called.ifEmpty { tr("新しいタブ") } }
    override val busy get() = browsing?.loading == true
    override val lasts get() = false
    override val unused get() = tab == 0L && browsing?.aim.isNullOrEmpty()

    override fun more() = Web()

    fun follow(row: JSONObject, busy: Boolean) {
        tab = row.optLong("tab")
        called = row.text("name")
        val url = row.text("url")
        if (busy || url == told) return
        told = url
        if (url.isEmpty()) return
        browsing?.visit(url) ?: run { later = url }
    }

    fun wake(context: Context) = browsing ?: Browsing(context.applicationContext).also {
        it.moved = { url -> moved(url) }
        browsing = it
        if (later.isNotEmpty()) it.visit(later)
    }

    override fun shut() {
        browsing?.shut()
    }
}

class Lead(private val m: Mobile, val pc: String) {
    var strip = ""
    var told: Any? = null
    var waits = 0
        private set
    var idle: () -> Unit = {}

    fun tab(pane: Pane) = when (pane) {
        is Far -> if (pane.pc == pc) pane.terminal ?: 0L else 0L
        is Web -> pane.tab
        else -> 0L
    }

    fun made(row: JSONObject, id: String): Pane {
        val tab = row.optLong("tab")
        if (row.text("kind") != "browser") return Far(m, pc, tab, row.text("name"), id = id)
        return Web(id).apply { moved = { url -> ask("page", json("tab" to tab, "url" to url), true) } }
    }

    fun open(shell: String) = send(json("do" to "open", "shell" to shell.ifEmpty { null }, "front" to true))

    fun ask(what: String, entries: JSONObject, holds: Boolean = false, quiet: Boolean = false, failed: () -> Unit = {}, done: (JSONObject) -> Unit = {}) =
        send(entries.with("do" to "strip", "strip" to what), holds, quiet, failed, done)

    private fun send(ask: JSONObject, holds: Boolean = false, quiet: Boolean = false, failed: () -> Unit = {}, done: (JSONObject) -> Unit = {}) {
        if (holds) waits++
        m.scope.launch {
            try { done(m.send(link("ask", "id" to pc, "ask" to ask))) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                if (!quiet) m.fail(failure.message ?: tr("PC に送れませんでした"))
                failed()
            } finally { if (holds && --waits == 0) idle() }
        }
    }

    fun name(key: String) {
        m.naming = key
    }

    fun end(tab: Long) = m.remote.push(pc, "end", "terminal" to tab)
}

class Terminal {
    val panes = mutableStateListOf<Pane>(Console().apply { starter = true })
    val behind = mutableStateListOf<JSONObject>()
    private var lead: Lead? = null
    private var wish = ""
    val web get() = pane as? Web ?: panes.filterIsInstance<Web>().lastOrNull()
    var index by mutableIntStateOf(0)
    var split by mutableStateOf(false)
    val pane get() = panes[index]
    val background = mutableStateListOf<Pane>()
    val strip = Strip({ panes.map { it.id } }, { pane.id }, ::settle)

    private fun settle(order: List<String>, active: String, closed: List<String>) {
        if (closed.isNotEmpty() && closed.size == panes.size) add(Console())
        val sorted = panes.sortedBy { pane -> order.indexOf(pane.id).let { if (it < 0) order.size else it } }
        if (sorted != panes.toList()) {
            panes.clear()
            panes.addAll(sorted)
        }
        index = sorted.indexOfFirst { it.id == active }.coerceAtLeast(0)
        for (id in closed) close(panes.indexOfFirst { it.id == id })
    }

    private fun place(next: List<Pane>) {
        val gone = panes.filterNot { it in next }
        index = 0
        panes.clear()
        panes.addAll(next)
        gone.forEach { it.shut() }
    }

    fun follow(m: Mobile, pc: String, strip: JSONObject) {
        val lead = led(m, pc)
        if (lead.strip == strip.toString()) return
        lead.strip = strip.toString()
        settle(lead)
        val kind = wish
        wish = ""
        if (kind.isNotEmpty()) turn(kind)
    }

    private fun led(m: Mobile, pc: String) = lead?.takeIf { it.pc == pc } ?: Lead(m, pc).also {
        lead = it
        it.idle = { replay(it) }
        strip.lead = ::gather
    }

    private fun replay(lead: Lead) {
        if (lead.strip.isEmpty()) return
        val rows = JSONObject(lead.strip).rows("tabs")
        for (pane in panes) if (pane is Web) rows.firstOrNull { it.optLong("tab") == pane.tab }?.let { pane.follow(it, false) }
    }

    private fun settle(lead: Lead) {
        val rows = panes.map { json("id" to it.id, "tab" to lead.tab(it), "led" to it.led, "spare" to (it.starter && it.unused)) }
        val asked = json("follow" to JSONObject(lead.strip), "panes" to rows, "active" to pane.id, "told" to lead.told, "busy" to (lead.waits > 0))
        val said = JSONObject(Main.call("", asked.toString()))
        lead.told = said.opt("told")
        val next = said.rows("panes").map { place ->
            val id = place.text("id")
            val row = place.optJSONObject("row")
            val pane = panes.firstOrNull { it.id == id } ?: lead.made(row ?: JSONObject(), id)
            if (row != null) {
                pane.led = true
                (pane as? Web)?.follow(row, lead.waits > 0)
            }
            pane
        }.ifEmpty { listOf(Console().apply { starter = true }) }
        if (next != panes.toList()) place(next)
        index = next.indexOfFirst { it.id == said.text("active") }.coerceAtLeast(0)
        if (next.size == 1) split = false
        behind.clear()
        behind.addAll(said.rows("behind"))
        strip.restore(said.rows("groups"))
    }

    private fun gather(what: JSONObject) {
        val lead = lead ?: return
        val ask = if (!what.has("tab")) what else {
            val tab = panes.firstOrNull { it.id == what.text("tab") }?.let(lead::tab) ?: 0L
            if (tab == 0L) return
            what.with("tab" to tab)
        }
        lead.ask(what.text("strip"), ask, done = { said -> said.optInt("made").let { if (it > 0) lead.name(strip.name(it)) } })
    }

    private fun ofPc(pane: Pane) = lead?.let { it.tab(pane) != 0L }

    fun groups(pane: Pane) = ofPc(pane) ?: true

    fun closes(pane: Pane) = panes.size > 1 || ofPc(pane) == true

    fun wants(kind: String) {
        if (lead == null) wish = kind
        turn(kind)
    }

    fun turn(kind: String) {
        val linked = kind == "browser" && lead != null
        fun spare(pane: Pane) = pane.starter && pane.unused
        if (kind == pane.kind && !(linked && spare(pane))) return
        val at = panes.indexOfLast { it.kind == kind && !(linked && spare(it)) }
        if (at >= 0) return select(at)
        if (linked || panes.size > 1 || !spare(pane)) return if (kind == "browser") addPage() else add(Console())
        val made = if (kind == "browser") Web() else Console()
        made.starter = true
        place(listOf(made))
    }

    fun addPage() {
        lead?.ask("page", json("url" to "")) ?: add(Web())
    }

    fun addFar(m: Mobile, pc: String, shell: String) {
        if (m.mirrored) led(m, pc).open(shell) else add(Far(m, pc, shell = shell))
    }

    fun raise(tab: Long) {
        lead?.ask("show", json("tab" to tab))
    }

    fun finish(tab: Long) {
        lead?.end(tab)
    }

    fun select(at: Int) {
        index = at
        strip.tidy()
        val tab = lead?.tab(pane) ?: 0L
        if (tab != 0L) lead?.ask("show", json("tab" to tab), holds = true, quiet = true)
    }

    fun bring(pane: Pane) {
        background.remove(pane)
        add(pane)
    }

    fun end(m: Mobile, pane: Pane) {
        if (pane is Far) return m.run {
            pane.finish()
            background.remove(pane)
        }.let {}
        background.remove(pane)
        if (pane is Console && pane.running.isNotEmpty()) m.github.stop(pane.running)
    }

    fun open(task: String, title: String) {
        if (panes.singleOrNull()?.unused == true) panes[0] = Console(task, title)
        else add(Console(task, title))
    }

    fun add(pane: Pane) {
        panes += pane
        select(panes.lastIndex)
    }

    fun show(m: Mobile, pc: String, terminal: Long, name: String) {
        val same = { pane: Pane -> pane is Far && pane.pc == pc && pane.terminal == terminal }
        val at = panes.indexOfFirst(same)
        val lead = if (m.mirrored) led(m, pc) else null
        if (at >= 0) select(at) else if (lead != null) lead.ask("show", json("tab" to terminal)) else background.firstOrNull(same)?.let(::bring) ?: add(Far(m, pc, terminal, name))
    }

    fun close(at: Int) {
        if (at !in panes.indices || !closes(panes[at])) return
        val lead = lead
        val tab = lead?.tab(panes[at]) ?: 0L
        if (lead != null && tab != 0L) lead.ask("shut", json("tab" to tab), failed = { settle(lead) })
        if (panes.size == 1) return place(listOf(Console().apply { starter = true }))
        val next = if (index > at || index == panes.lastIndex) index - 1 else index
        index = next.coerceAtLeast(0)
        val gone = panes.removeAt(at)
        if (gone.lasts && tab == 0L) background += gone else gone.shut()
        if (panes.size == 1) split = false
        strip.tidy()
    }

    private fun more() {
        when (val pane = pane) {
            is Web -> addPage()
            is Far -> if (lead?.pc == pane.pc) lead?.open(pane.shell) else add(pane.more())
            else -> add(pane.more())
        }
    }

    fun act(name: String) {
        when (name) {
            "ターミナルを追加" -> more()
            "前のターミナル" -> select(strip.step(index, -1))
            "次のターミナル" -> select(strip.step(index, 1))
            "ターミナルを分割" -> if (panes.size > 1) split = !split
            "ターミナルを閉じる" -> close(index)
        }
    }
}

@Composable
fun PaneBar(m: Mobile, terminal: Terminal) {
    val scroll = rememberScrollState()
    Snug {
        Line(Modifier.fillMaxWidth().height(TOUCH + 4.dp).bottomLine().padding(horizontal = s(2)), 0.dp) {
            Row(Modifier.weight(1f).fillMaxHeight().horizontalScroll(scroll), Arrangement.spacedBy(s(1)), Alignment.Bottom) {
                StripRow(m, terminal.strip, s(1)) { index -> terminal.panes.getOrNull(index)?.let { PaneTab(m, terminal, it, index) } }
                Box(Modifier.height(TOUCH), Alignment.Center) {
                    Btn(icon = "plus", fill = Fill.Ghost, size = Big.XS, tip = tr("ペインを追加"), tag = "pane-add", place = { at ->
                        m.layers.popup(at) { Places(m, terminal) }
                    }) {}
                }
            }
            if (terminal.background.isNotEmpty() || terminal.behind.isNotEmpty()) Btn(icon = "layers", fill = Fill.Ghost, size = Big.XS, tip = tr("バックグラウンド"), tag = "pane-background", place = { at ->
                m.layers.popup(at, Corner.TopRight) { Behind(m, terminal) }
            }) {}
            if (terminal.panes.size > 1) Btn(icon = "rows-2", fill = Fill.Ghost, size = Big.XS, tip = tr("分割"), tag = "pane-split", on = terminal.split) { terminal.split = !terminal.split }
            if (choices(m, terminal.pane).isNotEmpty()) Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.XS, tip = tr("操作"), tag = "terminal-menu", place = { at -> m.layers.menu(at, choices(m, terminal.pane), Corner.TopRight) }) {}
        }
    }
}

@Composable
fun TerminalPage(m: Mobile, window: Window) {
    val terminal = window.terminal
    LoadPcs(m)
    if (m.mirrored) m.remote.pcs.firstOrNull()?.text("id")?.let { pc -> key(pc) { Following(m, terminal, pc) } }
    LaunchedEffect(terminal.pane.kind) { if (window.place.tabbed && window.place.kind != terminal.pane.kind) window.swap(Place(terminal.pane.kind)) }
    Column(Modifier.fillMaxSize().imePadding().testTag("terminal-page")) {
        val web = terminal.pane as? Web
        if (terminal.split || web == null) TopRow(m, terminal) {
            Txt(terminal.pane.title, Modifier.weight(1f).testTag("title"), Size.BASE, bold = true, lines = 1)
        }
        val shown = if (terminal.split) terminal.panes.indices.toList() else listOf(terminal.index)
        for (index in shown) {
            val pane = terminal.panes.getOrNull(index) ?: continue
            key(pane.id) {
                val lowest = index == shown.last()
                val modifier = Modifier.fillMaxWidth().weight(1f)
                    .pointerInput(index) { awaitPointerEventScope { while (true) if (awaitPointerEvent(androidx.compose.ui.input.pointer.PointerEventPass.Initial).changes.any { it.pressed } && terminal.index != index) terminal.select(index) } }
                    .drawWithContent {
                        drawContent()
                        if (index != shown.first()) drawRect(DIM.copy(alpha = .4f), size = Extent(size.width, 1.dp.toPx()))
                        if (terminal.split && index == terminal.index) drawRect(C.primary, Offset.Zero, Extent(2.dp.toPx(), size.height))
                    }
                when (pane) {
                    is Console -> ConsoleView(m, pane, lowest, modifier)
                    is Web -> Browser(m, window, pane, if (lowest) modifier.foot() else modifier, if (terminal.split) null else terminal)
                    is Far -> FarView(m, pane, { at -> m.layers.menu(at, choices(m, pane), Corner.Free) }, lowest, modifier)
                }
            }
        }
    }
}

@Composable
private fun Following(m: Mobile, terminal: Terminal, pc: String) {
    val link = rememberLink(m, pc)
    LaunchedEffect(link.strip) { link.strip?.let { terminal.follow(m, pc, it) } }
}

@Composable
private fun Places(m: Mobile, terminal: Terminal) = Popover(Modifier.width(u(260)), corner = Round.md) {
    PlaceLine("smartphone", tr("この端末"), "pane-here") { m.layers.closeMenus(); terminal.add(Console()) }
    PlaceLine("globe", tr("ブラウザ"), "pane-page") { m.layers.closeMenus(); terminal.addPage() }
    for (row in m.remote.pcs) key(row.text("id")) { PcPlaces(m, terminal, row.text("id"), row.text("name")) }
}

@Composable
private fun PcPlaces(m: Mobile, terminal: Terminal, pc: String, name: String) {
    val link = rememberLink(m, pc)
    Box(Modifier.fillMaxWidth().bleed(s(1)).padding(vertical = s(1)).height(1.dp).background(C.border))
    Line(Modifier.fillMaxWidth().padding(horizontal = s(2), vertical = s(1))) {
        Quiet(name, Modifier.weight(1f), lines = 1)
        if (!link.ready) PcState(link)
    }
    if (link.error.isNotEmpty() && link.state != "open") Quiet(link.error, Modifier.padding(horizontal = s(2)).padding(bottom = s(1)))
    if (!link.ready) return
    fun add(shell: String) {
        m.layers.closeMenus()
        terminal.addFar(m, pc, shell)
    }
    PlaceLine("plus", tr("新しいターミナル"), "pc-new", link.shells.size > 1) { at ->
        if (link.shells.size < 2) add("")
        else m.layers.menu(at, link.shells.map { shell -> Choice(shell.text("name"), checked = shell.text("id") == link.shell) { add(shell.text("id")) } })
    }
    for (row in link.terminals.orEmpty()) key(row.optLong("id")) {
        PlaceLine(if (row.optBoolean("bot")) "bot" else "terminal", row.text("name"), "pc-terminal:${row.optLong("id")}") {
            m.layers.closeMenus()
            terminal.show(m, pc, row.getLong("id"), row.text("name"))
        }
    }
}

@Composable
private fun Behind(m: Mobile, terminal: Terminal) = Popover(Modifier.width(u(260)), corner = Round.md) {
    fun confirm(name: String, run: () -> Unit) =
        m.layers.confirm(tr("ターミナルを終了"), tr("PC の「{name}」を終了します。動いているコマンドも止まります。", "name" to name), tr("終了する", "terminal")) { run() }
    for (row in terminal.behind) {
        val tab = row.optLong("tab")
        key(tab) {
            Line(gap = 0.dp) {
                Box(Modifier.weight(1f)) {
                    PlaceLine("monitor", row.text("name"), "behind:$tab") {
                        m.layers.closeMenus()
                        terminal.raise(tab)
                    }
                }
                Btn(icon = "power", fill = Fill.Ghost, size = Big.S, tip = tr("終了", "terminal"), tag = "behind-end:$tab") {
                    m.layers.closeMenus()
                    confirm(row.text("name")) { terminal.finish(tab) }
                }
            }
        }
    }
    terminal.background.forEachIndexed { index, pane ->
        key(pane.id) {
            val name = pane.title.ifEmpty { tr("ペイン {n}", "n" to index + 1) }
            Line(gap = 0.dp) {
                Box(Modifier.weight(1f)) {
                    PlaceLine(pane.icon, name, "background:$index") {
                        m.layers.closeMenus()
                        terminal.bring(pane)
                    }
                }
                Btn(icon = "power", fill = Fill.Ghost, size = Big.S, tip = tr("終了", "terminal"), tag = "background-end:$index") {
                    m.layers.closeMenus()
                    if (pane is Far) confirm(name) { terminal.end(m, pane) }
                    else terminal.end(m, pane)
                }
            }
        }
    }
}

@Composable
private fun PlaceLine(icon: String, text: String, tag: String, more: Boolean = false, run: (Rect) -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Line(Modifier.fillMaxWidth().keep { bounds = it }.press(tag, active = C.accent, corner = Round.md) { run(bounds) }.heightIn(min = s(9)).padding(horizontal = s(2)), s(2.5f)) {
        Icon(icon, size = rem(1), tint = C.popoverText)
        Txt(text, Modifier.weight(1f), color = C.popoverText, lines = 1)
        if (more) Icon("chevron-right", size = rem(.75f), tint = C.mutedText)
    }
}

private fun choices(m: Mobile, pane: Pane) = when (pane) {
    is Console -> choices(m, pane)
    is Far -> choices(m, pane)
    else -> emptyList()
}

private fun choices(m: Mobile, pane: Far): List<Choice> = buildList {
    if (pane.terminal == null) return@buildList
    add(Choice(tr("貼り付け"), "clipboard-paste") { pane.paste(m.clipboard()) })
    if (!pane.sheet.empty) add(Choice(tr("画面をコピー"), "copy") { m.copy(pane.sheet.text()) })
    add(Choice(kind = "line"))
    add(Choice(tr("ターミナルを終了"), "power", danger = true) {
        m.layers.confirm(tr("ターミナルを終了"), tr("PC の「{name}」を終了します。動いているコマンドも止まります。", "name" to pane.title), tr("終了する", "terminal")) { pane.end() }
    })
}

private fun choices(m: Mobile, pane: Console): List<Choice> = if (pane.empty) emptyList() else listOf(
    Choice(tr("出力をコピー"), "copy") { m.copy(pane.output) },
    Choice(tr("画面を消す"), "eraser") { pane.wipe() },
)

@Composable
private fun PaneTab(m: Mobile, terminal: Terminal, pane: Pane, index: Int) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val on = index == terminal.index
    val tint = if (on) C.foreground else C.mutedText
    val many = terminal.panes.size > 1
    val shuts = terminal.closes(pane)
    val name = pane.title.ifEmpty { tr("ペイン {n}", "n" to index + 1) }
    val corner = u(7)
    val lit = many && on
    Line(
        Modifier.height(if (many) TOUCH else TOUCH + 3.dp).then(if (lit) Modifier.sheetEdge(C.border, corner) else Modifier)
            .clip(RoundedCornerShape(topStart = corner, topEnd = corner))
            .keep { bounds = it }.semantics { selected = on }.press("pane:$index", name, base = if (lit) C.accent else Color.Transparent, active = C.pressed, hold = { if (terminal.groups(pane)) m.layers.menu(bounds, terminal.strip.choices(m, pane.id), Corner.Free) }) { terminal.select(index) }
            .then(if (lit) Modifier.sheetMark(C.primary) else Modifier)
            .padding(start = if (shuts) s(2) else s(1), end = if (shuts) 0.dp else s(1)),
        s(1),
    ) {
        if (pane.busy) Spinner(s(3.5f)) else Icon(pane.icon, size = s(3.5f), tint = tint)
        Txt(name, Modifier.widthIn(max = u(160)).padding(horizontal = s(1)), size = Size.XS, color = tint, lines = 1)
        if (shuts) RemoveX(tr("{name} を閉じる", "name" to name), "pane-close:$index") { terminal.close(index) }
    }
}

@Composable
private fun ConsoleView(m: Mobile, pane: Console, lowest: Boolean, modifier: Modifier) {
    Column(modifier.background(PAPER).then(if (lowest) Modifier.foot() else Modifier)) {
        pane.Paper(Modifier.fillMaxWidth().weight(1f))
        Line(Modifier.fillMaxWidth().heightIn(min = u(36)).padding(start = u(12), end = s(1)), s(2)) {
            Txt("$", size = SHELL, color = if (pane.busy) DIM else PROMPT, mono = true)
            BasicTextField(
                pane.input, { pane.input = it },
                Modifier.weight(1f).focusRequester(pane.focus).testTag("terminal-input").semantics { contentDescription = tr("コマンド") }.onPreviewKeyEvent { event ->
                    val up = event.key == Key.DirectionUp
                    if (event.type != KeyEventType.KeyDown || !up && event.key != Key.DirectionDown) return@onPreviewKeyEvent false
                    pane.recall(up)
                    true
                },
                textStyle = style(SHELL, INK).copy(fontFamily = Look.mono), singleLine = true, cursorBrush = SolidColor(INK),
                keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, false, KeyboardType.Text, ImeAction.Send),
                keyboardActions = KeyboardActions(onSend = { pane.run(m, pane.input.text) }),
            )
            Row {
                if (pane.past.isNotEmpty()) Btn(icon = "history", fill = Fill.Ghost, size = Big.S, tip = tr("前に入力したコマンド"), tag = "terminal-history", tint = DIM, place = { at ->
                    m.layers.menu(at, pane.past.reversed().map { line -> Choice(line) { pane.fill(line) } })
                }) {}
                if (pane.running.isNotEmpty()) Btn(icon = "square", fill = Fill.Ghost, size = Big.S, tip = tr("止める"), tag = "terminal-stop", tint = INK) { m.github.stop(pane.running) }
                else Btn(
                    icon = "corner-down-left", fill = Fill.Ghost, size = Big.S, tip = tr("実行"), tag = "terminal-run",
                    enabled = !pane.busy && pane.input.text.isNotBlank(), tint = INK,
                ) { pane.run(m, pane.input.text) }
            }
        }
    }
}
