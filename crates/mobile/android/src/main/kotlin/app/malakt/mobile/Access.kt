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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

private fun ability(readOnly: Boolean) = if (readOnly) "読み取りのみ" else "読み書き"

private fun clientText(url: String, key: String): String {
    val server = json("type" to "http", "url" to url, "headers" to mapOf("Authorization" to "Bearer $key"))
    return json("mcpServers" to mapOf("malakt-mahoz" to server)).toString(2).replace("\\/", "/")
}

private fun Mobile.access(command: String, vararg entries: Pair<String, Any?>, then: (JSONObject) -> Unit = {}) = run {
    then(send(native("access", "command" to command, *entries)))
    load()
}

private fun Modifier.boxed() = edge(1.dp, C.border, RoundedCornerShape(Round.md))

@Composable
fun AccessKeys(m: Mobile) {
    var open by remember { mutableStateOf("") }
    var issued by remember { mutableStateOf<Pair<String, String>?>(null) }
    var adding by remember { mutableStateOf(false) }
    val keys = view(m, native("access", "command" to "list"))?.rows("keys") ?: return
    val shown = keys.firstOrNull { it.text("id") == open }
    Stack(Modifier.fillMaxWidth(), s(3)) {
        if (shown != null) {
            val id = shown.text("id")
            val name = shown.text("name")
            KeyDetail("アクセスキー", "key-back", { open = "" }, { issued?.takeIf { it.first == id }?.let { Issued(m, it.second) { issued = null } } }, {
                KeyLine("名前", true) { Txt(name, Modifier.padding(top = s(1))) }
                KeyLine("キー") { Txt(shown.text("masked"), Modifier.padding(top = s(1)), mono = true, lines = 1) }
                KeyLine("権限") { Txt(ability(shown.optBoolean("read_only")), Modifier.padding(top = s(1))) }
            }) {
                Plain("ローテート", "refresh-cw", tag = "key-rotate") {
                    m.layers.confirm("「$name」のローテート", "新しいキーを発行します。今のキーは使えなくなります。", "発行") {
                        m.access("rotate", "id" to id) { issued = id to it.text("secret") }
                    }
                }
                Btn("失効させる", "trash", fill = Fill.DangerFramed, size = Big.S, tag = "key-revoke") {
                    m.layers.confirm("「$name」の失効", "このキーは使えなくなります。元に戻せません。", "失効させる") { m.access("revoke", "id" to id) { open = "" } }
                }
            }
            return@Stack
        }
        if (keys.isEmpty() && !adding) Quiet("アクセスキーなし", Modifier.padding(horizontal = s(3), vertical = s(2)), Size.SM)
        if (keys.isNotEmpty()) Stack(Modifier.fillMaxWidth()) {
            for (key in keys) KeyRow("key-round", key.text("name"), listOf(ability(key.optBoolean("read_only")), key.text("masked")), "key:${key.text("id")}") { open = key.text("id") }
        }
        if (adding) NewKey({ adding = false }) { name, readOnly ->
            val known = keys.map { it.text("id") }
            m.access("issue", "name" to name, "read_only" to readOnly) { done ->
                done.rows("keys").firstOrNull { it.text("id") !in known }?.let {
                    issued = it.text("id") to done.text("secret")
                    adding = false
                    open = it.text("id")
                }
            }
        }
        else Btn("アクセスキーを発行", "plus", tag = "key-add") { adding = true }
    }
}

@Composable
private fun NewKey(close: () -> Unit, done: (String, Boolean) -> Unit) {
    var name by remember { mutableStateOf("") }
    var readOnly by remember { mutableStateOf(true) }
    val focus = remember { FocusRequester() }
    val issue = { if (name.isNotBlank()) done(name.trim(), readOnly) }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Stack(Modifier.fillMaxWidth().boxed().padding(s(3))) {
        Entry(name, { name = it }, Modifier.fillMaxWidth(), "名前", tag = "key-name", focus = focus, done = issue)
        Wrap(gap = s(1.5f)) {
            Pill("読み書き", !readOnly) { readOnly = false }
            Pill("読み取りのみ", readOnly) { readOnly = true }
        }
        Foot {
            Btn("キャンセル", fill = Fill.Ghost, size = Big.S, tag = "key-cancel", run = close)
            Btn("発行", fill = Fill.Primary, size = Big.S, tag = "key-issue", enabled = name.isNotBlank(), run = issue)
        }
    }
}

@Composable
fun Keyless(m: Mobile) {
    var open by remember { mutableStateOf("") }
    val rules = view(m, native("access", "command" to "list"))?.rows("rules") ?: return
    val shown = rules.firstOrNull { it.text("id") == open }
    val add = { readOnly: Boolean, then: () -> Unit ->
        val known = rules.map { it.text("id") }
        m.access("add_rule", "read_only" to readOnly) { done ->
            open = done.rows("rules").firstOrNull { it.text("id") !in known }?.text("id").orEmpty()
            then()
        }
        Unit
    }
    Stack(Modifier.fillMaxWidth(), s(3)) {
        if (shown != null) {
            val id = shown.text("id")
            val readOnly = shown.optBoolean("read_only")
            val turn = { next: Boolean -> if (next != readOnly) add(next) { m.access("remove_rule", "id" to id) } }
            KeyDetail("キーなしの接続", "keyless-back", { open = "" }, {}, {
                KeyLine("権限", true) {
                    Wrap(gap = s(1.5f)) {
                        Pill("読み書き", !readOnly) { turn(false) }
                        Pill("読み取りのみ", readOnly) { turn(true) }
                    }
                }
            }) {
                Btn("この決まりを外す", "trash", fill = Fill.DangerFramed, size = Big.S, tag = "keyless-remove") { m.access("remove_rule", "id" to id) { open = "" } }
            }
            return@Stack
        }
        if (rules.isEmpty()) Quiet("なし（アクセスキー必須）", Modifier.padding(horizontal = s(3), vertical = s(2)), Size.SM)
        else Stack(Modifier.fillMaxWidth()) {
            for (rule in rules) KeyRow("plug-zap", rule.text("name"), listOf(ability(rule.optBoolean("read_only"))), "keyless:${rule.text("id")}") { open = rule.text("id") }
        }
        Btn("キーなしの接続を追加", "plus", tag = "keyless-add") { add(true) {} }
    }
}

@Composable
private fun KeyRow(icon: String, title: String, facts: List<String>, tag: String, run: () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = u(52)).press(tag, active = C.muted, corner = Round.md, run = run).boxed().padding(horizontal = s(3), vertical = s(2)),
    Arrangement.spacedBy(s(3)), Alignment.CenterVertically,
) {
    Icon(icon, size = s(4), tint = C.mutedText)
    Stack(Modifier.weight(1f), s(.5f)) {
        Txt(title, lines = 1)
        for (fact in facts) Quiet(fact, lines = 1)
    }
    Icon("chevron-right", size = s(4), tint = C.mutedText)
}

@Composable
private fun KeyDetail(name: String, tag: String, back: () -> Unit, top: @Composable () -> Unit, lines: @Composable () -> Unit, foot: @Composable () -> Unit) =
    Stack(Modifier.fillMaxWidth()) {
        Btn(name, "chevron-left", fill = Fill.Ghost, size = Big.S, tip = "一覧に戻る", tag = tag, run = back)
        top()
        Column(Modifier.fillMaxWidth().boxed().padding(horizontal = s(3))) { lines() }
        Wrap(gap = s(1.5f)) { foot() }
    }

@Composable
private fun KeyLine(name: String, first: Boolean = false, content: @Composable () -> Unit) =
    Beside(u(96), s(3), u(100), (if (first) Modifier else Modifier.topLine(C.border.copy(alpha = C.border.alpha * .6f))).padding(vertical = s(2.5f)), { Quiet(name, Modifier.padding(top = s(1)), Size.SM) }, content)

@Composable
private fun Issued(m: Mobile, secret: String, hide: () -> Unit) {
    var url by remember { mutableStateOf("") }
    LaunchedEffect(secret) { url = runCatching { m.send(native("mcp", "command" to "status")).text("url") }.getOrDefault("") }
    Stack(Modifier.fillMaxWidth().clip(RoundedCornerShape(Round.md)).background(C.secondary).padding(s(3))) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2))) {
            Txt("発行したキー（表示は今回のみ）", Modifier.weight(1f))
            Btn("隠す", "x", fill = Fill.Ghost, size = Big.S, tag = "key-hide", run = hide)
        }
        SelectionContainer { Txt(secret, Modifier.testTag("key-secret"), mono = true) }
        Wrap(gap = s(1.5f)) {
            Plain("キーをコピー", "copy", tag = "key-copy") { m.copy(secret, "アクセスキーをコピーしました。") }
            if (url.isNotEmpty()) Plain("MCP の設定（JSON）", "braces", tag = "key-config") { m.copy(clientText(url, secret), "MCP の設定をコピーしました。") }
        }
    }
}

@Composable
fun HttpSetting(m: Mobile, label: @Composable () -> Unit) {
    var state by remember(m.profile) { mutableStateOf<JSONObject?>(null) }
    var fixed by remember(m.profile) { mutableStateOf(false) }
    var port by remember(m.profile) { mutableStateOf("") }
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
                    val next = m.send(native("mcp", "command" to command, "port" to (port.toIntOrNull() ?: 0), "fixed" to fixed, "epoch" to (state?.optLong("epoch") ?: 0)))
                    state = next
                    fixed = next.optBoolean("fixed")
                    port = next.text("port")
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
            if (running) Plain("停止する", "square", tag = "http-stop", enabled = !busy) { call("stop") }
            else Plain("起動する", "play", tag = "http-start", enabled = !busy && state != null && (port.toIntOrNull() ?: 0) in 1..65535) { call("start") }
        }
        Line {
            Box(Modifier.size(s(2)).clip(CircleShape).background(if (running) C.success else C.mutedText))
            Txt(if (running) "受付中" else "停止中", Modifier.testTag("http-state"), color = if (running) ink() else C.mutedText, lines = 1)
        }
        if (running) Stack(Modifier.fillMaxWidth(), s(1)) {
            SelectionContainer { Txt(url, Modifier.testTag("http-url"), mono = true) }
            Wrap(gap = s(1)) {
                Btn("URL をコピー", "copy", fill = Fill.Ghost, size = Big.S, tag = "http-copy") { m.copy(url, "URL をコピーしました。") }
                Btn("MCP の設定（JSON）", "braces", fill = Fill.Ghost, size = Big.S, tag = "http-config") { m.copy(clientText(url, "<ACCESS_KEY>"), "MCP の設定をコピーしました。") }
            }
        }
        Wrap(Modifier.fillMaxWidth(), s(3)) {
            Quiet("ポート", Modifier.width(u(96)), Size.SM)
            Line(gap = s(1.5f)) {
                Pill("自動", !fixed, !running) { fixed = false }
                Pill("固定", fixed, !running) { fixed = true }
            }
            if (fixed && !running) Entry(port, { next -> port = next.filter(Char::isDigit).take(5) }, Modifier.widthIn(max = u(120)), tip = "ポート", tag = "http-port", small = true, mono = true, kind = KeyboardType.Number)
            else Quiet(if (fixed) port else "$port（空きポートを自動で選択）", size = Size.SM)
        }
        if (fault.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(s(1.5f))) {
            Icon("circle-alert", Modifier.padding(top = s(.5f)), s(4), C.danger)
            Txt(fault, color = C.danger)
        }
    }
}
