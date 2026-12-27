package app.malakt.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

private const val DAILY = "per_day"

private fun clientText(url: String, key: String): String {
    val server = json("type" to "http", "url" to url, "headers" to mapOf("Authorization" to "Bearer $key"))
    return json("mcpServers" to mapOf("malakt-mahoz" to server)).toString(2).replace("\\/", "/")
}

class Access {
    var open by mutableStateOf("")
    var naming by mutableStateOf(false)
    var daily by mutableStateOf(false)
    var issued by mutableStateOf<Pair<String, String>?>(null)
    var issuing = false

    fun show(id: String) {
        open = id
        naming = false
        daily = false
    }
}

val LocalAccess = compositionLocalOf<Access> { error("access") }

private fun Mobile.access(command: String, id: String = "", vararg values: Pair<String, String>, then: (JSONObject) -> Unit = {}) = run {
    then(send(native("access", "command" to command, "id" to id, "values" to json(*values))))
    load()
}

private fun Modifier.boxed() = edge(1.dp, C.border, RoundedCornerShape(Round.md))

@Composable
fun AccessKeys(m: Mobile) {
    val access = LocalAccess.current
    val told = view(m, native("access", "command" to "list")) ?: return
    val keys = told.rows("keys")
    val key = keys.firstOrNull { it.text("id") == access.open }
    if (key != null) return KeyDetail(m, access, told, key)
    Stack(Modifier.fillMaxWidth(), s(3)) {
        if (keys.isEmpty()) Quiet(tr("アクセスキーなし"), Modifier.padding(horizontal = s(3), vertical = s(2)), Size.SM)
        else Stack(Modifier.fillMaxWidth()) { for (row in keys) KeyRow("key-round", row, "key:${row.text("id")}") { access.show(row.text("id")) } }
        Btn(tr("アクセスキーを発行"), "plus", tag = "key-add") {
            if (access.issuing) return@Btn
            access.issuing = true
            m.access("issue") {
                access.show(it.text("made"))
                access.issued = it.text("made") to it.text("secret")
                access.naming = true
            }.invokeOnCompletion { access.issuing = false }
        }
    }
}

@Composable
fun Keyless(m: Mobile) {
    val access = LocalAccess.current
    val told = view(m, native("access", "command" to "list")) ?: return
    val rules = told.rows("rules")
    val rule = rules.firstOrNull { it.text("id") == access.open }
    if (rule != null) return KeyDetail(m, access, told, rule, true)
    Stack(Modifier.fillMaxWidth(), s(3)) {
        if (rules.isEmpty()) Quiet(tr("なし（アクセスキー必須）"), Modifier.padding(horizontal = s(3), vertical = s(2)), Size.SM)
        else Stack(Modifier.fillMaxWidth()) { for (row in rules) KeyRow("plug-zap", row, "keyless:${row.text("id")}") { access.show(row.text("id")) } }
        Btn(tr("キーなしで使える時間を追加"), "plus", tag = "keyless-add", wraps = true) { m.access("add_rule") { access.show(it.text("made")) } }
    }
}

@Composable
private fun KeyRow(icon: String, key: JSONObject, tag: String, run: () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = u(52)).press(tag, active = C.muted, corner = Round.md, run = run).boxed().padding(horizontal = s(3), vertical = s(2)),
    Arrangement.spacedBy(s(3)), Alignment.CenterVertically,
) {
    Icon(icon, size = s(4), tint = C.mutedText)
    Stack(Modifier.weight(1f), s(.5f)) {
        Row(horizontalArrangement = Arrangement.spacedBy(s(2))) {
            Txt(key.text("title"), Modifier.weight(1f))
            val color = if (key.optBoolean("usable")) C.foreground else C.danger
            Txt(key.text("state"), Modifier.edge(1.dp, color.copy(alpha = color.alpha * .5f), CircleShape).padding(horizontal = s(2), vertical = s(.5f)), Size.XS, color, lines = 1)
        }
        for (fact in key.strings("facts")) Quiet(fact)
    }
    Icon("chevron-right", size = s(4), tint = C.mutedText)
}

@Composable
private fun KeyDetail(m: Mobile, access: Access, told: JSONObject, key: JSONObject, rule: Boolean = false) {
    val id = key.text("id")
    val activity = LocalContext.current as Main
    val held = key.optBoolean("while_locked")
    val owned = { what: String, run: () -> Unit -> if (m.lockEnabled) activity.confirm(what, run) else run() }
    val reads = key.optBoolean("read_only")
    Stack(Modifier.fillMaxWidth()) {
        Btn(if (rule) tr("キーなしの接続") else tr("アクセスキー"), "chevron-left", fill = Fill.Ghost, size = Big.S, tip = tr("一覧に戻る"), tag = if (rule) "keyless-back" else "key-back") { access.show("") }
        access.issued?.takeIf { it.first == id }?.let { Issued(m, it.second) { access.issued = null } }
        Column(Modifier.fillMaxWidth().boxed().padding(horizontal = s(2))) {
            if (!rule) {
                KeyLine(tr("名前"), true) { KeyName(m, access, key) }
                KeyLine(tr("キー")) {
                    Stack(gap = s(.5f)) {
                        Txt(key.text("masked"), mono = true)
                        Quiet(key.text("issued"))
                    }
                }
            }
            KeyLine(tr("状態"), rule) {
                val usable = key.optBoolean("usable")
                Txt(if (usable) key.text("state") else tr("無効（{state}）", "state" to key.text("state")), Modifier.testTag("key-state"), color = if (usable) ink() else C.danger)
            }
            KeyLine(tr("権限")) {
                Wrap(gap = s(1.5f)) {
                    for ((on, name) in listOf(false to tr("読み書き"), true to tr("読み取りのみ"))) Pill(name, reads == on, tag = "key-read:$on") { if (reads != on) m.access("read_only", id, "value" to "$on") }
                }
            }
            KeyLine(tr("ロック中", "access")) {
                Wrap(gap = s(1.5f)) {
                    for ((on, name) in listOf(true to tr("アクセスを許可する"), false to tr("アクセスを不可能にする"))) Pill(name, held == on, tag = "key-locked:$on") {
                        val put = { m.access("while_locked", id, "value" to "$on"); Unit }
                        if (held == on) Unit
                        else if (on) owned(if (rule) tr("ロック中もキーなしの接続を許可する") else tr("ロック中もこのアクセスキーを許可する"), put)
                        else put()
                    }
                }
            }
            KeyLine(tr("開始")) {
                Wrap(gap = s(1)) {
                    Moment(m, key, "starts", tr("開始"), if (rule) tr("追加時") else tr("発行時"))
                    if (!key.isNull("starts")) Btn(tr("外す"), fill = Fill.Ghost, size = Big.S, tag = "key-starts-clear") { m.access("starts", id) }
                }
            }
            KeyLine(tr("期限", "access")) {
                Wrap(gap = s(1)) {
                    Moment(m, key, "expires", tr("期限", "access"), tr("なし"))
                    Btn(tr("期間"), "chevron-down", fill = Fill.Ghost, size = Big.S, tag = "key-presets", place = { at ->
                        m.layers.menu(at, told.rows("presets").map { row -> Choice(row.text("name")) { m.access("expires_in", id, "value" to row.text("id")) } })
                    }) {}
                }
            }
            KeyLine(tr("利用時間")) { Hours(m, access, told, key) }
        }
        Wrap(gap = s(1.5f)) {
            if (rule) Btn(tr("この決まりを外す"), "trash", fill = Fill.DangerFramed, size = Big.S, tag = "keyless-remove") { m.access("remove_rule", id) { access.show("") } }
            else {
                Plain(tr("ローテート"), "refresh-cw", tag = "key-rotate") { at ->
                    val turn = {
                        m.access("rotate", id) {
                            access.issued = id to it.text("secret")
                            m.say(tr("アクセスキー「{name}」をローテートしました。", "name" to key.text("name")))
                        }
                        Unit
                    }
                    m.layers.menu(at, listOf(Choice(tr("新しいキーを発行する（今のキーは使えなくなります）"), whole = true) { if (held) owned(tr("ロック中も使えるアクセスキーをローテートする"), turn) else turn() }))
                }
                Btn(tr("失効させる"), "trash", fill = Fill.DangerFramed, size = Big.S, tag = "key-revoke", place = { at ->
                    m.layers.menu(at, listOf(Choice(tr("このキーを失効させる（元に戻せません）"), whole = true) {
                        m.access("revoke", id) {
                            access.show("")
                            if (access.issued?.first == id) access.issued = null
                            m.say(tr("アクセスキー「{name}」を失効させました。", "name" to key.text("name")))
                        }
                    }))
                }) {}
            }
        }
    }
}

@Composable
private fun KeyLine(name: String, first: Boolean = false, content: @Composable () -> Unit) = Stack(
    Modifier.fillMaxWidth().then(if (first) Modifier else Modifier.topLine(C.border.copy(alpha = C.border.alpha * .6f))).padding(vertical = s(2.5f)), s(1),
) {
    Quiet(name, size = Size.SM)
    content()
}

@Composable
private fun KeyName(m: Mobile, access: Access, key: JSONObject) {
    val name = key.text("name")
    if (!access.naming) return Row(
        Modifier.heightIn(min = u(26)).press("key-name", active = C.muted, corner = Round.md) { access.naming = true }.padding(horizontal = s(2)),
        Arrangement.spacedBy(s(1.5f)), Alignment.CenterVertically,
    ) {
        Txt(name, Modifier.weight(1f, false), lines = 1)
        Icon("pencil", size = rem(.875f), tint = C.mutedText)
    }
    var text by remember { mutableStateOf(name) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val save = {
        if (access.naming) {
            access.naming = false
            if (text.isNotBlank() && text.trim() != name) m.access("name", key.text("id"), "value" to text.trim())
        }
    }
    Entry(text, { text = it }, Modifier.fillMaxWidth(), tip = tr("アクセスキーの名前"), tag = "key-name-input", small = true, focus = focus, all = true, leave = save, done = save)
}

@Composable
private fun Moment(m: Mobile, key: JSONObject, field: String, name: String, none: String) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Box(
        Modifier.keep { bounds = it }.heightIn(min = s(6)).press("key-$field", active = C.pressed, corner = Round.md) {
            m.pickDate(bounds, key.text(field), JSONObject()) { m.access(field, key.text("id"), "value" to it) }
        }.semantics { onClick(tr("{label}を変更", "label" to name), null) }.padding(horizontal = s(2)),
        contentAlignment = Alignment.CenterStart,
    ) { Txt(key.text("${field}Text").ifEmpty { none }, color = if (key.isNull(field)) C.mutedText else ink(), lines = 1) }
}

@Composable
private fun Hours(m: Mobile, access: Access, told: JSONObject, key: JSONObject) {
    val id = key.text("id")
    val days = key.grid("days")
    val used = days.count { it.isNotEmpty() }
    val mode = if (access.daily && used > 0) DAILY else key.text("hours")
    Stack(Modifier.fillMaxWidth()) {
        Wrap(gap = s(1.5f)) {
            for (row in told.rows("modes")) Pill(row.text("name"), row.text("id") == mode, tag = "key-hours:${row.text("id")}") {
                access.daily = row.text("id") == DAILY
                m.access("hours", id, "value" to row.text("id"))
            }
        }
        if (mode == DAILY) Stack(Modifier.fillMaxWidth(), s(1)) {
            days.forEachIndexed { day, ranges ->
                val on = ranges.isNotEmpty()
                val name = told.strings("weekdays")[day]
                Wrap(gap = s(3), gapY = s(1)) {
                    Line(Modifier.size(u(64), u(28))) {
                        Toggle(on, enabled = !on || used > 1, tip = name, tag = "key-day:$day") {
                            access.daily = true
                            m.access("day", id, "day" to "$day")
                        }
                        Txt(name, lines = 1)
                    }
                    if (on) Stack(gap = s(1)) { ranges.forEachIndexed { slot, range -> RangeLine(m, id, range, "$day", "day" to "$day", "slot" to "$slot") } }
                    else Box(Modifier.heightIn(min = u(28)), contentAlignment = Alignment.CenterStart) { Quiet(tr("なし"), size = Size.SM) }
                }
            }
        }
        else days.firstOrNull { it.isNotEmpty() }?.firstOrNull()?.takeIf { mode != "always" }?.let { RangeLine(m, id, it, "all") }
    }
}

@Composable
private fun RangeLine(m: Mobile, id: String, range: JSONObject, name: String, vararg at: Pair<String, String>) {
    val from = range.optInt("from")
    val to = range.optInt("to")
    val times: @Composable (String, Int, String) -> Unit = { side, now, tip ->
        Plain(clock(now), "chevron-down", tag = "key-$side:$name", tip = "$tip ${clock(now)}") { bounds ->
            m.layers.menu(bounds, range.strings("${side}s").map(String::toInt).map { time -> Choice(clock(time), checked = time == now) { m.access(side, id, "value" to "$time", *at) } }, most = u(320))
        }
    }
    Wrap(gap = s(1)) {
        times("from", from, tr("始まりの時刻"))
        Txt("〜", lines = 1)
        if (to <= from) Quiet(tr("翌日"), size = Size.SM, lines = 1)
        times("to", to, tr("終わりの時刻"))
    }
}

private fun clock(minutes: Int) = "%d:%02d".format(minutes / 60, minutes % 60)

@Composable
private fun Issued(m: Mobile, secret: String, hide: () -> Unit) {
    var url by remember { mutableStateOf("") }
    LaunchedEffect(secret) { url = runCatching { m.send(native("mcp", "command" to "status")).text("url") }.getOrDefault("") }
    Stack(Modifier.fillMaxWidth().clip(RoundedCornerShape(Round.md)).background(C.secondary).padding(s(3))) {
        Line(Modifier.fillMaxWidth()) {
            Txt(tr("発行したキー（表示は今回のみ）"), Modifier.weight(1f))
            Btn(tr("隠す"), "x", fill = Fill.Ghost, size = Big.S, tag = "key-hide", run = hide)
        }
        SelectionContainer { Txt(secret, Modifier.testTag("key-secret"), mono = true) }
        Wrap(gap = s(1.5f)) {
            Plain(tr("キーをコピー"), "copy", tag = "key-copy") { m.copy(secret, tr("アクセスキーをコピーしました。")) }
            if (url.isNotEmpty()) Plain(tr("MCP の設定（JSON）"), "braces", tag = "key-config", wraps = true) { m.copy(clientText(url, secret), tr("MCP の設定をコピーしました。")) }
        }
    }
}

@Composable
fun HttpSetting(m: Mobile, label: @Composable () -> Unit) {
    var state by remember(m.profile) { mutableStateOf<JSONObject?>(null) }
    var fixed by remember(m.profile) { mutableStateOf(false) }
    var port by remember(m.profile) { mutableStateOf("") }
    var host by remember(m.profile) { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var fault by remember { mutableStateOf("") }
    val owner = LocalLifecycleOwner.current
    val url = state?.text("url").orEmpty()
    val running = url.isNotEmpty()
    val call: (String) -> Unit = { command ->
        if (!busy && !m.locked) {
            busy = true
            fault = ""
            m.scope.launch {
                try {
                    val next = m.send(native("mcp", "command" to command, "port" to (port.toIntOrNull() ?: 0), "fixed" to fixed, "host" to host, "epoch" to (state?.optLong("epoch") ?: 0)))
                    state = next
                    fixed = next.optBoolean("fixed")
                    port = next.text("port")
                    host = next.text("host")
                } catch (cancelled: CancellationException) { throw cancelled }
                catch (failure: Exception) { fault = failure.message.orEmpty() }
                finally { busy = false }
            }
        }
    }
    LaunchedEffect(m.profile, owner) { owner.repeatOnLifecycle(Lifecycle.State.RESUMED) { call("status") } }
    Stack(Modifier.fillMaxWidth()) {
        Line(Modifier.fillMaxWidth(), s(4)) {
            Box(Modifier.weight(1f)) { label() }
            if (running) Plain(tr("停止する"), "square", tag = "http-stop", enabled = !busy) { call("stop") }
            else Plain(tr("起動する"), "play", tag = "http-start", enabled = !busy && state != null && (port.toIntOrNull() ?: 0) in 1..65535) { call("start") }
        }
        Line {
            Box(Modifier.size(s(2)).clip(CircleShape).background(if (running) C.success else C.mutedText))
            Txt(if (running) tr("受付中") else tr("停止中"), Modifier.testTag("http-state"), color = if (running) ink() else C.mutedText, lines = 1)
        }
        if (running) Stack(Modifier.fillMaxWidth(), s(1)) {
            SelectionContainer { Txt(url, Modifier.testTag("http-url"), mono = true) }
            Wrap(gap = s(1)) {
                Btn(tr("URL をコピー"), "copy", fill = Fill.Ghost, size = Big.S, tag = "http-copy") { m.copy(url, tr("URL をコピーしました。")) }
                Btn(tr("MCP の設定（JSON）"), "braces", fill = Fill.Ghost, size = Big.S, tag = "http-config") { m.copy(clientText(url, "<ACCESS_KEY>"), tr("MCP の設定をコピーしました。")) }
            }
        }
        Wrap(Modifier.fillMaxWidth(), s(3)) {
            Quiet(tr("ポート"), Modifier.width(u(96)), Size.SM)
            Line(gap = s(1.5f)) {
                Pill(tr("自動"), !fixed, !running) { fixed = false }
                Pill(tr("固定"), fixed, !running) { fixed = true }
            }
            if (fixed && !running) Entry(port, { next -> port = next.filter(Char::isDigit).take(5) }, Modifier.widthIn(max = u(120)), tip = tr("ポート"), tag = "http-port", small = true, mono = true, kind = KeyboardType.Number)
            else Quiet(if (fixed) port else tr("{port}（空きポートを自動で選択）", "port" to port), size = Size.SM)
        }
        Wrap(Modifier.fillMaxWidth(), s(3)) {
            Quiet(tr("ホスト"), Modifier.width(u(96)), Size.SM)
            if (!running) Entry(host, { next -> host = next }, Modifier.widthIn(max = u(160)), tip = tr("ホスト"), tag = "http-host", small = true, mono = true, kind = KeyboardType.Uri)
            else Quiet(host, size = Size.SM)
        }
        if (fault.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(s(1.5f))) {
            Icon("circle-alert", Modifier.padding(top = s(.5f)), s(4), C.danger)
            Txt(fault, color = C.danger)
        }
    }
}
