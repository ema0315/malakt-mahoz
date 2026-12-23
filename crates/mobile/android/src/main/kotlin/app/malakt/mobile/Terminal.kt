package app.malakt.mobile

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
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

private fun chatKey(bot: String) = "chat:$bot"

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

abstract class Pane {
    val id: String = UUID.randomUUID().toString()
    abstract val icon: String
    abstract val title: String
    abstract val busy: Boolean
    abstract fun more(): Pane
}

class Console(val task: String = "", override val title: String = "") : Pane() {
    override val icon get() = "terminal"
    val focus = FocusRequester()
    private val lines = mutableStateListOf<Printout>()
    private val runs = mutableListOf<Int>()
    val past = mutableStateListOf<String>()
    var input by mutableStateOf(TextFieldValue())
    var given by mutableStateOf("")
    override var busy by mutableStateOf(false)
        private set
    var program by mutableStateOf<LocalProgram?>(null)
        private set
    var running by mutableStateOf("")
        private set
    var columns = 0
    private var step = 0
    private var mark = 0

    override fun more() = Console()

    val empty get() = lines.isEmpty()
    val output get() = quoted(0)
    val latest get() = quoted(runs.lastOrNull() ?: 0)

    private fun quoted(from: Int) = lines.drop(from).joinToString("\n") { (if (it.kind == Kind.Prompt) "$ " else "") + it.text.text }

    private fun put(kind: Kind, text: String) {
        if (kind == Kind.Prompt) runs += lines.size
        lines += printed(text).map { Printout(kind, it) }
    }

    private fun show(text: String) {
        lines.removeRange(mark, lines.size)
        if (text.isNotEmpty()) put(Kind.Plain, text)
    }

    fun wipe() {
        mark = 0
        lines.clear()
        runs.clear()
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
            m.layers.confirm("シェルで実行", line.removePrefix("sh "), "今回だけ実行", false) { run(m, line, true) }
            return
        }
        if (input.text.trim() == line) input = TextFieldValue()
        if (past.lastOrNull() != line) past += line
        step = 0
        if (line == "clear") return wipe()
        val target = m.profile
        val request = if (shell) native("shell", "line" to line.removePrefix("sh "), "input" to given, "task" to task.ifEmpty { null }) else native("console", "line" to line, "input" to given)
        val local = if (line.startsWith("tui ")) LocalProgram() else null
        val initial = given
        program = local
        val github = local == null && (line.startsWith("gh ") || " | gh " in line)
        put(Kind.Prompt, line)
        mark = lines.size
        given = ""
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
                if (local != null) {
                    val text = local.execute(m, target, line.removePrefix("tui "), initial)
                    if (!m.locked && m.profile == target) show(text)
                    return@launch
                }
                val reply = m.send(if (github) request.with("values" to m.github.values() + mapOf("id" to running, "columns" to columns.toString())) else request, target)
                follower?.cancel()
                if (m.locked || m.profile != target) return@launch
                show(reply.text("output"))
                for (link in reply.strings("links")) m.browse(link)
                if (reply.optBoolean("changed")) m.load()
                if (reply.text("created").isNotEmpty()) m.arrange(reply.text("created"), false)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { if (m.profile == target) put(Kind.Fault, failure.message ?: "実行できませんでした") }
            finally {
                follower?.cancel()
                program = null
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
        Box(modifier.onSizeChanged { columns = ((it.width - edge) / glyph).toInt() }.pointerInput(this) { detectTapGestures { focus.requestFocus() } }.testTag("terminal-output").semantics { contentDescription = "出力" }) {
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

class Terminal {
    val panes = mutableStateListOf<Pane>(Console())
    var index by mutableIntStateOf(0)
    var split by mutableStateOf(false)
    val pane get() = panes[index]

    fun open(task: String, title: String) {
        val only = panes.singleOrNull() as? Console
        if (only != null && only.task.isEmpty() && only.empty && !only.busy && only.input.text.isEmpty()) panes[0] = Console(task, title)
        else add(Console(task, title))
    }

    fun add(pane: Pane) {
        panes += pane
        index = panes.lastIndex
    }

    fun show(m: Mobile, pc: String, terminal: Long, name: String) {
        val at = panes.indexOfFirst { it is Far && it.pc == pc && it.terminal == terminal }
        if (at < 0) add(Far(m, pc, terminal, name)) else index = at
    }

    fun hand(line: String, text: String) {
        val at = if (pane is Console) index else panes.indexOfFirst { it is Console }
        if (at < 0) add(Console()) else index = at
        val console = pane as Console
        console.given = text
        console.fill(line)
    }

    fun stopPrograms() {
        for (pane in panes) (pane as? Console)?.program?.stopped = true
    }

    fun close(at: Int) {
        if (panes.size < 2 || at !in panes.indices) return
        val next = if (index > at || index == panes.lastIndex) index - 1 else index
        index = next.coerceAtLeast(0)
        (panes[at] as? Console)?.program?.stopped = true
        panes.removeAt(at)
        if (panes.size == 1) split = false
    }

    fun act(name: String) {
        when (name) {
            "ターミナルを追加" -> add(pane.more())
            "前のターミナル" -> index = (index + panes.size - 1) % panes.size
            "次のターミナル" -> index = (index + 1) % panes.size
            "ターミナルを分割" -> if (panes.size > 1) split = !split
            "ターミナルを閉じる" -> close(index)
        }
    }
}

@Composable
fun TerminalPage(m: Mobile, window: Window) {
    val terminal = window.terminal
    val scroll = rememberScrollState()
    LoadPcs(m)
    Column(Modifier.fillMaxSize().imePadding().testTag("terminal-page")) {
        Line(Modifier.fillMaxWidth().height(u(30)).bottomLine().padding(horizontal = s(2)), s(1)) {
            Row(Modifier.weight(1f).fillMaxHeight().horizontalScroll(scroll), Arrangement.spacedBy(s(1)), Alignment.Bottom) {
                terminal.panes.forEachIndexed { index, pane -> key(pane.id) { PaneTab(terminal, pane, index) } }
                Box(Modifier.height(u(26)), Alignment.Center) {
                    Btn(icon = "plus", fill = Fill.Ghost, size = Big.XS, tip = "ペインを追加", tag = "pane-add", place = { at ->
                        if (m.remote.pcs.isEmpty()) terminal.add(Console()) else m.layers.popup(at) { Places(m, terminal) }
                    }) {}
                }
            }
            if (terminal.panes.size > 1) Btn(icon = "rows-2", fill = Fill.Ghost, size = Big.XS, tip = "分割", tag = "pane-split", on = terminal.split) { terminal.split = !terminal.split }
            Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.XS, tip = "操作", tag = "terminal-menu", place = { at -> m.layers.menu(at, choices(m, window, terminal.pane), Corner.TopRight) }) {}
        }
        val shown = if (terminal.split) terminal.panes.indices.toList() else listOf(terminal.index)
        for (index in shown) {
            val pane = terminal.panes.getOrNull(index) ?: continue
            key(pane.id) {
                val lowest = index == shown.last()
                val modifier = Modifier.fillMaxWidth().weight(1f)
                    .pointerInput(index) { awaitPointerEventScope { while (true) if (awaitPointerEvent(androidx.compose.ui.input.pointer.PointerEventPass.Initial).changes.any { it.pressed }) terminal.index = index } }
                    .drawWithContent {
                        drawContent()
                        if (index != shown.first()) drawRect(DIM.copy(alpha = .4f), size = Extent(size.width, 1.dp.toPx()))
                        if (terminal.split && index == terminal.index) drawRect(C.primary, Offset.Zero, Extent(2.dp.toPx(), size.height))
                    }
                when (pane) {
                    is Console -> ConsoleView(m, pane, lowest, modifier)
                    is Far -> FarView(m, pane, { at -> m.layers.menu(at, choices(m, window, pane), Corner.Free) }, lowest, modifier)
                }
            }
        }
    }
}

@Composable
private fun Places(m: Mobile, terminal: Terminal) = Popover(Modifier.width(u(260)), corner = Round.md) {
    PlaceLine("smartphone", "この端末", "pane-here") { m.layers.closeMenus(); terminal.add(Console()) }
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
        terminal.add(Far(m, pc, shell = shell))
    }
    PlaceLine("plus", "新しいターミナル", "pc-new", link.shells.size > 1) { at ->
        if (link.shells.size < 2) add("")
        else m.layers.menu(at, link.shells.map { shell -> Choice(shell.text("name"), checked = shell.text("id") == link.shell) { add(shell.text("id")) } })
    }
    for (row in link.terminals.orEmpty()) key(row.optLong("id")) {
        PlaceLine(if (row.optBoolean("bot")) "sparkles" else "terminal", row.text("name"), "pc-terminal:${row.optLong("id")}") {
            m.layers.closeMenus()
            terminal.show(m, pc, row.getLong("id"), row.text("name"))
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

private fun choices(m: Mobile, window: Window, pane: Pane) = when (pane) {
    is Console -> choices(m, window, pane)
    is Far -> choices(m, window, pane)
    else -> emptyList()
}

private fun Mobile.quoting(text: () -> String) = Choice("チャットに引用", "text-quote", menu = shell.rows("bots").map { bot ->
    Choice(bot.text("name"), face = bot) { quote(bot.text("id"), "引用（ターミナル）\n```\n${text()}\n```") }
})

private fun choices(m: Mobile, window: Window, pane: Far): List<Choice> = buildList {
    if (pane.terminal == null) return@buildList
    add(Choice("貼り付け", "clipboard-paste") { pane.paste(m.clipboard()) })
    if (!pane.sheet.empty) {
        add(Choice("画面をコピー", "copy") { m.copy(pane.sheet.text(), "コピーしました") })
        add(m.quoting { pane.sheet.text() })
    }
    add(Choice(kind = "line"))
    add(Choice("ターミナルを終了", "power", danger = true) {
        m.layers.confirm("ターミナルを終了", "PC の「${pane.title}」を終了します。動いているコマンドも止まります。", "終了する") { pane.end() }
    })
}

fun Mobile.commands(fill: (String) -> Unit): List<Choice> = buildList {
    val jobs = base.obj("jobs")
    if (jobs.text("shell").isNotEmpty()) add(Choice("AI のコマンド", "sparkles") { fill(jobs.text("shell")) })
    if (jobs.text("usage").isNotEmpty()) add(Choice("使用量のコマンド", "gauge") { fill(jobs.text("usage")) })
    add(Choice("対話実行", "terminal") { programs("対話実行") { fill("tui ${it.text("id")} ") } })
    add(Choice("外部コマンド", "package") { programs("外部コマンド") { fill("run ${it.text("id")} ") } })
}

private fun choices(m: Mobile, window: Window, pane: Console): List<Choice> {
    val bots = m.shell.rows("bots")
    val key = { bot: JSONObject -> bot.text("id").let { m.talks[it]?.draft ?: chatKey(it) } }
    val drafts = bots.filter { m.drafts[key(it)].isNotEmpty() }
    return buildList {
        add(Choice("コマンド", "terminal", menu = listOf("help", "tasks", "spaces", "people", "files", "usage", "tools").map { line -> Choice(line) { pane.run(m, line) } }))
        add(Choice("シェル", "square-terminal") { pane.fill("sh ") })
        add(Choice("GitHub", "github") { pane.fill("gh ") })
        addAll(m.commands(pane::fill))
        if (drafts.isNotEmpty()) add(Choice("下書きを入力に渡す", "file-input", menu = drafts.map { bot ->
            Choice(bot.text("name"), face = bot) { pane.given = m.drafts[key(bot)] }
        }))
        add(Choice(kind = "line"))
        add(Choice("完了チケット", "ticket-check") { m.ticket() })
        if (m.remote.pcs.isEmpty()) add(Choice("PC を追加", "monitor") { m.addPc() })
        if (pane.empty) return@buildList
        add(Choice(kind = "line"))
        add(m.quoting { pane.latest })
        add(Choice("出力をコピー", "copy") { m.copy(pane.output, "コピーしました") })
        add(Choice("画面を消す", "eraser") { pane.wipe() })
    }
}

@Composable
private fun PaneTab(terminal: Terminal, pane: Pane, index: Int) {
    val on = index == terminal.index
    val tint = if (on) C.foreground else C.mutedText
    val many = terminal.panes.size > 1
    val name = pane.title.ifEmpty { "ペイン ${index + 1}" }
    val corner = u(7)
    val lit = many && on
    Line(
        Modifier.height(if (many) u(26) else u(30) - 1.dp).then(if (lit) Modifier.sheetEdge(C.border, corner) else Modifier)
            .clip(RoundedCornerShape(topStart = corner, topEnd = corner))
            .semantics { selected = on }.press("pane:$index", name, base = if (lit) C.accent else Color.Transparent, active = C.pressed) { terminal.index = index }
            .then(if (lit) Modifier.sheetMark(C.primary) else Modifier)
            .padding(start = if (many) s(2) else s(1), end = s(1)),
        s(1),
    ) {
        if (pane.busy) Spinner(s(3.5f)) else Icon(pane.icon, size = s(3.5f), tint = tint)
        Txt(name, Modifier.widthIn(max = u(160)).padding(horizontal = s(1)), size = Size.XS, color = tint, lines = 1)
        if (many) RemoveX("$name を閉じる", "pane-close:$index") { terminal.close(index) }
    }
}

@Composable
private fun ConsoleView(m: Mobile, pane: Console, lowest: Boolean, modifier: Modifier) {
    val program = pane.program
    if (program != null) {
        GridPage(m, program, { at ->
            m.layers.menu(at, listOf(Choice("出力をコピー", "copy") { m.copy(program.sheet.text(), "コピーしました") }), Corner.Free)
        }, lowest, modifier)
        return
    }
    Column(modifier.background(PAPER).then(if (lowest) Modifier.foot() else Modifier)) {
        pane.Paper(Modifier.fillMaxWidth().weight(1f))
        if (pane.given.isNotEmpty()) Line(Modifier.fillMaxWidth().padding(horizontal = u(12)), s(1)) {
            Icon("file-input", size = rem(.875f), tint = DIM)
            Txt(pane.given, Modifier.weight(1f), Size.XS, DIM, lines = 1)
            Btn(icon = "x", fill = Fill.Ghost, size = Big.XS, tip = "入力を外す", tag = "drop-input", tint = DIM) { pane.given = "" }
        }
        Line(Modifier.fillMaxWidth().heightIn(min = u(36)).padding(start = u(12), end = s(1)), s(2)) {
            Txt("$", size = SHELL, color = if (pane.busy) DIM else PROMPT, mono = true)
            BasicTextField(
                pane.input, { pane.input = it },
                Modifier.weight(1f).focusRequester(pane.focus).testTag("terminal-input").semantics { contentDescription = "コマンド" }.onPreviewKeyEvent { event ->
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
                if (pane.past.isNotEmpty()) Btn(icon = "history", fill = Fill.Ghost, size = Big.S, tip = "前に入力したコマンド", tag = "terminal-history", tint = DIM, place = { at ->
                    m.layers.menu(at, pane.past.reversed().map { line -> Choice(line) { pane.fill(line) } })
                }) {}
                if (pane.running.isNotEmpty()) Btn(icon = "square", fill = Fill.Ghost, size = Big.S, tip = "止める", tag = "terminal-stop", tint = INK) { m.github.stop(pane.running) }
                else Btn(
                    icon = "corner-down-left", fill = Fill.Ghost, size = Big.S, tip = "実行", tag = "terminal-run",
                    enabled = !pane.busy && pane.input.text.isNotBlank(), tint = INK,
                ) { pane.run(m, pane.input.text) }
            }
        }
    }
}

suspend fun Mobile.programRows() = send(native("program", "command" to "list", "name" to "", "path" to "")).rows("items")

fun Mobile.programs(pick: ((JSONObject) -> Unit)? = null) = programs(if (pick == null) "外部コマンド" else "ACP エージェント", pick)

fun Mobile.programs(title: String, pick: ((JSONObject) -> Unit)?) = layers.dialog(title) { layer -> Programs(this@programs, layer, pick) }

fun Mobile.ticket() = layers.dialog("完了チケット") { layer -> Ticket(this@ticket, layer) }

@Composable
private fun Programs(m: Mobile, layer: Layer, pick: ((JSONObject) -> Unit)?) {
    val scope = rememberCoroutineScope()
    var rows by remember { mutableStateOf<List<JSONObject>?>(null) }
    var name by remember { mutableStateOf("") }
    var fault by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    fun work(block: suspend () -> Unit) {
        if (busy) return
        busy = true
        fault = ""
        scope.launch {
            try { block() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: "変更できませんでした" }
            finally { busy = false }
        }
    }
    suspend fun change(command: String, name: String, path: String) = m.send(native("program", "command" to command, "name" to name, "path" to path)).rows("items")
    val add = rememberLauncherForActivityResult(OpenDocument()) { uri: Uri? ->
        if (uri != null) work {
            rows = m.staged(uri) { file -> change("install", name, file.absolutePath) }
            name = ""
        }
    }
    LaunchedEffect(Unit) { work { rows = m.programRows() } }
    Stack(Modifier.fillMaxWidth(), s(3)) {
        rows?.let { shown ->
            if (shown.isEmpty()) Quiet("外部コマンドはありません", size = Size.SM)
            Stack(Modifier.fillMaxWidth(), s(.5f)) {
                for (row in shown) key(row.text("id")) {
                    val id = row.text("id")
                    Line(Modifier.fillMaxWidth(), s(1)) {
                        Line(
                            Modifier.weight(1f).press("program:$id", id, enabled = pick != null, corner = Round.md) {
                                pick?.invoke(row)
                                m.layers.close(layer)
                            }.padding(s(2)),
                        ) {
                            Icon("package", size = rem(.875f), tint = C.mutedText)
                            Txt(id, mono = true, lines = 1)
                        }
                        Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = "$id を削除", tag = "program-remove:$id") {
                            m.layers.confirm("外部コマンドを削除", "「$id」を削除します。元に戻せません。", "削除する") { work { rows = change("remove", id, row.text("hash")) } }
                        }
                    }
                }
            }
        }
        Line(Modifier.fillMaxWidth()) {
            Entry(name, { name = it }, Modifier.weight(1f), "名前", tag = "program-name", mono = true, kind = KeyboardType.Ascii)
            Btn("Wasm を追加", "package-plus", tag = "program-add", enabled = name.isNotEmpty(), busy = busy) { add.launch(arrayOf("*/*")) }
        }
        if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("fault"), color = C.danger)
    }
}

@Composable
private fun Ticket(m: Mobile, layer: Layer) {
    val profile = remember { m.profile }
    val scope = rememberCoroutineScope()
    var secret by remember { mutableStateOf("") }
    var stamp by remember { mutableStateOf("") }
    var title by remember { mutableStateOf("") }
    var place by remember { mutableStateOf("") }
    var report by remember { mutableStateOf("") }
    var fault by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    DisposableEffect(m) {
        m.sensitive = true
        onDispose { m.sensitive = false }
    }
    LaunchedEffect(m.locked, m.profile) { if (m.locked || m.profile != profile) m.layers.close(layer) }
    fun submit() {
        if (busy || m.locked || profile != m.profile || secret.isEmpty()) return
        val last = stamp.isNotEmpty()
        val request = if (last) native("ticket", "secret" to secret, "expected" to stamp, "body" to report) else native("ticket", "secret" to secret)
        busy = true
        fault = ""
        scope.launch {
            try {
                val reply = m.send(request, profile)
                if (m.locked || profile != m.profile) return@launch
                if (last) {
                    m.layers.close(layer)
                    m.say("完了を報告しました")
                    m.run { m.load() }
                } else {
                    title = reply.text("title")
                    place = reply.text("scope")
                    stamp = reply.text("stamp")
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                stamp = ""
                fault = failure.message ?: "確認できませんでした"
            } finally { busy = false }
        }
    }
    Stack(Modifier.fillMaxWidth(), s(3)) {
        if (stamp.isEmpty()) Entry(secret, { secret = it }, Modifier.fillMaxWidth(), "チケット", tag = "ticket-secret", secret = true, enabled = !busy, action = ImeAction.Go, done = ::submit)
        else {
            Stack(Modifier.fillMaxWidth(), s(.5f)) {
                Txt(title)
                if (place.isNotEmpty()) Quiet(place)
            }
            Entry(report, { report = it }, Modifier.fillMaxWidth(), "完了報告", tag = "ticket-report", enabled = !busy, lines = 4)
        }
        if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("fault"), color = C.danger)
        Foot {
            if (stamp.isEmpty()) Btn("対象を確認", fill = Fill.Primary, tag = "ticket-check", enabled = secret.isNotEmpty(), busy = busy) { submit() }
            else {
                Btn("チケットを変更", fill = Fill.Ghost, tag = "ticket-change", enabled = !busy) {
                    stamp = ""
                    secret = ""
                    report = ""
                }
                Btn("完了を報告", fill = Fill.Primary, tag = "ticket-send", enabled = report.isNotBlank(), busy = busy) { submit() }
            }
        }
    }
}
