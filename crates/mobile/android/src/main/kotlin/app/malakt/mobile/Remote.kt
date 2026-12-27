package app.malakt.mobile

import android.os.Build
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

const val LINK_CODE = "malakt-link:"

fun pc(command: String, vararg entries: Pair<String, Any?>) = native("pc", "command" to command, *entries)
fun link(what: String, vararg entries: Pair<String, Any?>) = json("link" to what, *entries)

class Link(private val m: Mobile, val pc: String) {
    var state by mutableStateOf("closed")
        private set
    var error by mutableStateOf("")
        private set
    var shells by mutableStateOf(emptyList<JSONObject>())
        private set
    var shell by mutableStateOf("")
        private set
    var terminals by mutableStateOf<List<JSONObject>?>(null)
        private set

    var strip by mutableStateOf<JSONObject?>(null)
        private set

    val ready get() = state == "open"

    suspend fun follow(terminal: Long? = null, begin: suspend () -> Unit = {}, draw: (JSONObject) -> Unit = {}) = m.remote.using {
        while (true) {
            snapshotFlow { m.awake }.first { it }
            try { listen(terminal, begin, draw) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                state = "closed"
                error = failure.message.orEmpty()
                delay(2000)
            }
            delay(200)
        }
    }

    private suspend fun listen(terminal: Long?, begin: suspend () -> Unit, draw: (JSONObject) -> Unit) {
        m.send(pc("open", "id" to pc, "secret" to m.connections.linkKey, "lock" to m.lockEnabled))
        begin()
        var seen = 0L
        while (m.awake) {
            val news = m.hear(link("wait", "id" to pc, "after" to seen, "terminal" to terminal, "shown" to seen))
            seen = news.getLong("revision")
            val opened = !ready && news.text("state") == "open"
            state = news.text("state")
            error = news.text("why")
            if (opened) m.remote.load()
            if (state == "closed") return
            if (state == "open") {
                shells = news.rows("shells")
                shell = news.text("shell")
                terminals = news.rows("terminals")
                strip = news.optJSONObject("strip")
            }
            news.optJSONObject("screen")?.let(draw)
        }
    }

    suspend fun ask(what: String, vararg entries: Pair<String, Any?>): JSONObject = m.send(link("ask", "id" to pc, "ask" to json("do" to what, *entries)))
}

class Outbox(private val m: Mobile, private val pc: String) {
    private val queue = ArrayDeque<JSONObject>()
    private var busy = false

    fun push(ask: JSONObject) {
        if (!joined(ask)) queue.addLast(ask)
        if (busy) return
        busy = true
        m.scope.launch {
            try { while (queue.isNotEmpty()) deliver(queue.removeFirst()) } finally { busy = false }
        }
    }

    private suspend fun deliver(ask: JSONObject) {
        try { m.send(link("ask", "id" to pc, "ask" to ask)) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { if (ask.text("do") !in setOf("view", "leave", "fit", "scroll")) m.fail(failure.message ?: tr("PC に送れませんでした")) }
    }

    private fun joined(ask: JSONObject): Boolean {
        val last = queue.lastOrNull() ?: return false
        if (last.text("do") != ask.text("do") || last.text("terminal") != ask.text("terminal")) return false
        when (ask.text("do")) {
            "type" -> last.put("text", last.text("text") + ask.text("text"))
            "press" -> last.put("keys", wrap(last.strings("keys") + ask.strings("keys")))
            "scroll" -> last.put("line", ask.get("line"))
            "fit" -> last.put("cols", ask.getInt("cols")).put("rows", ask.getInt("rows"))
            else -> return false
        }
        return true
    }
}

class Remote(private val m: Mobile) {
    var pcs by mutableStateOf(emptyList<JSONObject>())
        private set
    private var users = 0
    private val boxes = HashMap<String, Outbox>()
    private val shown = HashMap<Pair<String, Long>, Far>()

    fun name(id: String) = pcs.firstOrNull { it.text("id") == id }?.text("name").orEmpty()

    suspend fun load() = withContext(Dispatchers.Main.immediate) {
        val target = m.profile
        val rows = m.send(pc("list"), target).rows("pcs")
        if (target != m.profile || m.locked) return@withContext
        val changed = rows.toString() != pcs.toString()
        pcs = rows
        if (changed) m.loadJobs()
    }

    fun forget() {
        pcs = emptyList()
        shown.clear()
    }

    fun change(request: JSONObject) = m.run {
        m.send(request)
        load()
    }

    suspend fun <T> using(block: suspend () -> T): T = withContext(Dispatchers.Main.immediate) {
        users++
        try { block() }
        finally {
            users--
            if (users == 0) m.scope.launch {
                delay(400)
                ease()
            }
        }
    }

    fun ease() {
        if (users != 0 && m.awake) return
        m.scope.launch {
            rest(false).join()
            if (m.awake) m.feed()
        }
    }

    fun rest(now: Boolean) = m.scope.launch { m.send(link("rest", "now" to now)) }

    fun push(pc: String, what: String, vararg entries: Pair<String, Any?>) = boxes.getOrPut(pc) { Outbox(m, pc) }.push(json("do" to what, *entries))

    fun show(pane: Far, terminal: Long, cols: Int, rows: Int) {
        shown[pane.pc to terminal] = pane
        push(pane.pc, "view", "terminal" to terminal, "cols" to cols, "rows" to rows)
    }

    fun hide(pane: Far, terminal: Long) {
        if (shown[pane.pc to terminal] !== pane) return
        shown.remove(pane.pc to terminal)
        push(pane.pc, "leave", "terminal" to terminal)
    }
}

@Composable
fun rememberLink(m: Mobile, pc: String): Link {
    val link = remember(m, pc) { Link(m, pc) }
    LaunchedEffect(link) { link.follow() }
    return link
}

@Composable
fun LoadPcs(m: Mobile) = LaunchedEffect(m.stamp, m.profile) {
    try { m.remote.load() }
    catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { m.fail(failure.message ?: tr("PC の一覧を読み込めませんでした")) }
}

@Composable
fun Pcs(m: Mobile, label: @Composable () -> Unit) {
    LoadPcs(m)
    Stack(Modifier.fillMaxWidth().testTag("pcs")) {
        label()
        for (row in m.remote.pcs) key(row.text("id")) { PcRow(m, row) }
        Plain(tr("デバイス間同期"), "refresh-cw", tag = "pc-add") { m.addPc() }
    }
}

@Composable
fun Lamp(color: Color) = Box(Modifier.size(s(2)).clip(CircleShape).background(color))

@Composable
fun PcState(link: Link) = Line(gap = s(1)) {
    val (word, color) = when {
        link.state == "refused" -> tr("登録なし") to C.danger
        link.state == "open" -> tr("接続中") to C.success
        link.state == "opening" && link.error.isEmpty() -> tr("接続待ち") to null
        else -> tr("未接続") to C.mutedText
    }
    if (color == null) Spinner(s(2.5f)) else Lamp(color)
    Quiet(word, Modifier.testTag("pc-state"), lines = 1)
}

@Composable
private fun PcRow(m: Mobile, row: JSONObject) {
    val id = row.text("id")
    val name = row.text("name")
    val link = rememberLink(m, id)
    Line(Modifier.fillMaxWidth().panel(Color.Transparent, C.border, Round.md).padding(start = s(3), end = s(1)).padding(vertical = s(2)).testTag("pc:$name"), s(3)) {
        Icon("monitor", size = rem(1.125f), tint = C.mutedText)
        Stack(Modifier.weight(1f), s(.5f)) {
            Name(m, "pc:$id", name, Modifier.fillMaxWidth()) { m.remote.change(pc("rename", "id" to id, "name" to it)) }
            PcState(link)
            if (link.error.isNotEmpty() && link.state != "open") Quiet(link.error)
        }
        Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.S, tip = tr("{name} のメニュー", "name" to name), tag = "pc-menu", place = { at ->
            m.layers.menu(at, listOf(
                Choice(tr("名前を変更"), "pen") { m.naming = "pc:$id" },
                Choice(tr("登録を取り消す"), "trash", danger = true) {
                    m.layers.confirm(tr("登録を取り消す"), tr("「{name}」の登録を取り消します。使うときは追加し直します。", "name" to name), tr("取り消す")) { m.remote.change(pc("forget", "id" to id)) }
                },
            ), Corner.TopRight)
        }) {}
    }
}

fun Mobile.addPc() {
    val join = Joining(this)
    layers.dialog(tr("デバイス間同期")) { layer -> AddPc(this@addPc, join) { layers.close(layer) } }
}

private fun Mobile.deviceName() = Settings.Global.getString(getApplication<android.app.Application>().contentResolver, "device_name")?.takeIf { it.isNotBlank() } ?: Build.MODEL

private class Joining(private val m: Mobile) {
    var close: () -> Unit = {}
    var name by mutableStateOf("")
        private set
    var fault by mutableStateOf("")
        private set
    var busy by mutableStateOf(false)
        private set
    var tried by mutableStateOf("")
        private set
    var typed by mutableStateOf(TextFieldValue())
        private set
    var asked by mutableStateOf<JSONObject?>(null)
        private set
    private var turn = 0
    private var stroke = 0

    suspend fun listen() {
        while (true) {
            val heard = m.hear(link("nearby", "shown" to asked?.text("code").orEmpty()))
            asked = heard.takeIf { it.text("code").isNotEmpty() }
            if (!heard.optBoolean("listens")) delay(5000)
        }
    }

    fun answer(yes: Boolean) {
        val code = asked?.text("code") ?: return
        asked = null
        m.run {
            m.send(link("answer", "yes" to yes))
            if (yes) start(code)
        }
    }

    fun deaf() {
        m.scope.launch { runCatching { m.send(link("deaf")) } }
    }

    fun scan(code: String) {
        if (code != tried) start(code)
    }

    fun type(next: TextFieldValue) {
        val same = next.text == typed.text
        typed = next
        if (same) return
        val mine = ++stroke
        val end = next.selection.end == next.text.length
        m.run {
            val shown = m.send(pc("typing", "text" to next.text))
            if (mine != stroke) return@run
            val text = shown.text("text")
            if (text != typed.text) typed = TextFieldValue(text, if (end) TextRange(text.length) else typed.selection)
            if (shown.optBoolean("done")) start(text)
        }
    }

    fun start(code: String) {
        if (busy) return
        val mine = ++turn
        tried = code
        busy = true
        fault = ""
        name = ""
        m.scope.launch {
            try {
                val kept = m.pcSecret()
                val asked = m.send(pc("join", "code" to code, "name" to m.deviceName(), "secret" to kept, "lock" to m.lockEnabled))
                if (mine != turn) return@launch quit()
                if (kept.isEmpty()) m.connections.linkKey = asked.text("secret")
                name = asked.text("name")
                val done = m.send(pc("joined"))
                if (mine != turn) return@launch
                m.joined(asked.text("profile"), done.obj("pc"))
                close()
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { if (mine == turn) fault = failure.message ?: tr("PC とつながりませんでした") }
            finally { if (mine == turn) busy = false }
        }
    }

    private fun quit() {
        m.scope.launch { runCatching { m.send(pc("cancel")) } }
    }

    fun stop() {
        if (!busy) return
        turn++
        busy = false
        quit()
    }
}

@Composable
private fun AddPc(m: Mobile, join: Joining, close: () -> Unit) {
    val activity = LocalActivity.current
    val lan = rememberLan()
    var asking by remember { mutableStateOf(true) }
    LaunchedEffect(m.lockEnabled) { if (m.lockEnabled) lan { asking = false } }
    join.close = close
    DisposableEffect(join) { onDispose {
        if (activity?.isChangingConfigurations != true) join.stop()
        join.deaf()
    } }
    if (m.lockEnabled && !asking && !join.busy) LaunchedEffect(join) {
        try { join.listen() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { m.fail(failure.message ?: tr("PC からの登録を待てませんでした")) }
    }
    val asked = join.asked
    if (!m.lockEnabled) NeedsLock(m, Modifier.fillMaxWidth().padding(vertical = s(6)))
    else if (join.busy) Column(
        Modifier.fillMaxWidth().padding(vertical = s(8)).testTag("pc-joining"), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally,
    ) {
        Icon("monitor", size = rem(3), tint = C.mutedText)
        if (join.name.isNotEmpty()) Txt(join.name, Modifier.testTag("pc-name"), Size.LG, align = TextAlign.Center)
        Line {
            Spinner()
            Txt(if (join.name.isEmpty()) tr("接続しています") else tr("PC で「はい」を押すと開きます"))
        }
        Btn(tr("中止", "button"), tag = "pc-stop") { join.stop() }
    } else if (asked != null) Column(
        Modifier.fillMaxWidth().padding(vertical = s(8)).testTag("pc-asked"), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally,
    ) {
        Icon("monitor", size = rem(3), tint = C.mutedText)
        Txt(asked.text("name"), Modifier.testTag("pc-name"), Size.LG, align = TextAlign.Center)
        Txt(tr("同期しますか？"))
        Line {
            Btn(tr("いいえ"), tag = "pc-no") { join.answer(false) }
            Btn(tr("はい"), fill = Fill.Primary, tag = "pc-yes") { join.answer(true) }
        }
    } else {
        if (asking) Spacer(Modifier.fillMaxWidth().aspectRatio(1f))
        else Scanner(Modifier.fillMaxWidth().aspectRatio(1f)) { join.scan(it) }
        if (join.fault.isNotEmpty()) Line(Modifier.fillMaxWidth()) {
            Txt(join.fault, Modifier.weight(1f).testTag("fault"), color = C.danger)
            Btn(tr("再試行"), "refresh-cw", size = Big.S, tag = "pc-retry") { join.start(join.tried) }
        }
        Stack(Modifier.fillMaxWidth(), s(1)) {
            Quiet(tr("コード"))
            Field(join.typed, join::type, Modifier.fillMaxWidth(), "XXXX XXXX XXXX XXXX", tip = tr("コード"), tag = "pc-code", mono = true, size = Size.LG)
        }
    }
}
