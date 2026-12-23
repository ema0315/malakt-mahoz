package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import org.json.JSONObject

@Composable
fun AiSetting(m: Mobile, seat: Seat, row: JSONObject) {
    val served = seat.served()
    val name = row.text("name")
    when (row.text("look")) {
        "service" -> Plain(served.name, tag = "service", tip = name, wide = true, more = true) { at ->
            m.layers.popup(at) { layer ->
                ServicePick(m, served.id) {
                    m.layers.close(layer)
                    seat.service(it)
                }
            }
        }
        "model" -> Plain(m.modelName(served.own, served.model), tag = "model", tip = name, wide = true, more = true) { at ->
            m.layers.popup(at) { layer ->
                ModelPick(m, served.own, served.model) {
                    m.layers.close(layer)
                    seat.model(it)
                }
            }
        }
        "effort" -> Depths(m, seat, served)
        "coordinator" -> Coordinator(m, row, served)
        else -> key(served.id, m.profile) {
            when (row.text("look")) {
                "custom" -> if (m.mirrored) CustomOnPc(m, row) else CustomSetting(m, served)
                "server" -> ServerSetting(m, served, name)
                "plan" -> PlanSetting(m.plan, if (m.mirrored) row.text("text").ifEmpty { null } else m.plan.account)
                "key" -> if (m.mirrored) KeySetting(row.text("text"), !row.optBoolean("needed"), row.optBoolean("own"), name, { m.put(row, "") }) { m.put(row, it) }
                else KeySetting(served.own.token.let { if (it.isEmpty()) "" else masked(it) }, served.kind != "api", true, name, { m.dropKey(served) }) { m.keep(served.row, served.own.copy(token = it)) }
                else -> AgentSetting(m, served)
            }
        }
    }
}

fun Mobile.steps(served: Served): List<Pair<String, String>> {
    told(served.own)?.let { return it }
    val told = listed(served.own)?.efforts.orEmpty()
    return if (told.isNotEmpty()) efforts.filter { it.first == "default" || it.first in told } else if (served.row.optBoolean("effort")) efforts else emptyList()
}

@Composable
private fun Depths(m: Mobile, seat: Seat, served: Served) {
    Wrap(gap = s(1)) { for ((id, label) in m.steps(served)) Ticked(label, id == served.effort, "effort:$id") { seat.effort(id) } }
}

@Composable
fun Ticked(label: String, on: Boolean, tag: String, run: () -> Unit) = Row(
    Modifier.heightIn(min = s(7)).press(tag, base = if (on) C.primary else C.background, active = if (on) C.primaryPressed else C.pressed, corner = Round.md, run = run)
        .edge(1.dp, if (on) C.primary else C.input, RoundedCornerShape(Round.md)).semantics { selected = on }.padding(horizontal = s(2.5f)),
    Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
) {
    if (on) Icon("check", size = s(3), tint = C.primaryText)
    Txt(label, size = Size.XS, color = if (on) C.primaryText else ink(), lines = 1)
}

@Composable
private fun Coordinator(m: Mobile, row: JSONObject, served: Served) {
    val now = row.text("value")
    Plain(if (now.isEmpty()) "今のモデル" else m.modelName(served.own, now), modifier = Modifier.widthIn(max = CONTROL), tag = "coordinator", tip = row.text("name"), more = true) { at ->
        val all = m.models(served.own)
        val shown = all.filter { it.optBoolean("listed") || it.text("id") == now }.ifEmpty { all }
        m.layers.menu(at, listOf(Choice("今のモデル", checked = now.isEmpty()) { m.put(row, "") }) + shown.map { model ->
            val id = model.text("id")
            Choice(model.text("name"), checked = id == now) { m.put(row, id) }
        })
    }
}

@Composable
private fun CustomSetting(m: Mobile, served: Served) {
    var name by remember { mutableStateOf(served.own.nickname.orEmpty()) }
    var url by remember { mutableStateOf(served.own.endpoint) }
    var removing by remember { mutableStateOf(false) }
    val save = {
        val place = url.trim()
        val named = served.own.copy(nickname = name.trim().ifEmpty { null })
        val next = if (named.endpoint == place) named else named.copy(endpoint = place, token = "")
        if (next != served.own) m.keep(served.row, next)
    }
    if (removing) Wrap(Modifier.fillMaxWidth(), end = true) {
        Txt("「${served.name}」を本当に削除していいですか？")
        Btn("いいえ", fill = Fill.Ghost, size = Big.S) { removing = false }
        Btn("はい", fill = Fill.Danger, size = Big.S, tag = "custom-remove-yes") {
            m.forget(served.row)
            name = ""
            url = Connection.make(served.row).endpoint
            removing = false
        }
    }
    else Stack(Modifier.fillMaxWidth()) {
        Line(Modifier.fillMaxWidth(), s(1)) {
            Entry(name, { name = it }, Modifier.weight(1f), "名前", tag = "custom-name", small = true, leave = save, done = save)
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = "サービスを削除", tag = "custom-remove") { removing = true }
        }
        Entry(url, { url = it }, Modifier.fillMaxWidth(), "https://", "接続先", "custom-url", small = true, kind = KeyboardType.Uri, leave = save, done = save)
    }
}

@Composable
private fun CustomOnPc(m: Mobile, row: JSONObject) {
    var name by remember(row.text("name")) { mutableStateOf(row.text("name")) }
    var url by remember(row.text("url")) { mutableStateOf(row.text("url")) }
    var removing by remember { mutableStateOf(false) }
    val save = { shape: String -> m.put(row, json("name" to name.trim(), "url" to url.trim(), "shape" to shape).toString()) }
    val leave = { if (name.trim() != row.text("name") || url.trim() != row.text("url")) save(row.text("shape")) }
    if (removing) Wrap(Modifier.fillMaxWidth(), end = true) {
        Txt("「${row.text("name")}」を本当に削除していいですか？")
        Btn("いいえ", fill = Fill.Ghost, size = Big.S) { removing = false }
        Btn("はい", fill = Fill.Danger, size = Big.S, tag = "custom-remove-yes") { m.put(row, "") }
    }
    else Stack(Modifier.fillMaxWidth()) {
        Wrap(gap = s(1)) {
            for (shape in row.rows("shapes")) Ticked(shape.text("name"), shape.text("id") == row.text("shape"), "custom-shape:${shape.text("id")}") { save(shape.text("id")) }
        }
        Line(Modifier.fillMaxWidth(), s(1)) {
            Entry(name, { name = it }, Modifier.weight(1f), "名前", tag = "custom-name", small = true, leave = leave, done = leave)
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = "サービスを削除", tag = "custom-remove") { removing = true }
        }
        Entry(url, { url = it }, Modifier.fillMaxWidth(), row.text("hint"), "接続先", "custom-url", small = true, kind = KeyboardType.Uri, leave = leave, done = leave)
    }
}

@Composable
private fun ServerSetting(m: Mobile, served: Served, tip: String) {
    var url by remember { mutableStateOf(served.own.endpoint) }
    val save = { if (url.trim() != served.own.endpoint) m.keep(served.row, served.own.copy(endpoint = url.trim(), token = "")) }
    Line(Modifier.fillMaxWidth(), s(1)) {
        Entry(url, { url = it }, Modifier.weight(1f), "https://", tip, "server-url", small = true, kind = KeyboardType.Uri, leave = save, done = save)
        Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = "モデル一覧を更新", tag = "server-models", enabled = m.lists(served.own), busy = m.listed(served.own)?.busy == true) { m.listModels(served.own, true) }
    }
    m.listed(served.own)?.fault?.takeIf { it.isNotEmpty() }?.let { Txt(it, Modifier.testTag("server-fault"), Size.XS, C.danger) }
}

@Composable
private fun PlanSetting(plan: Plan, account: String?) {
    Line(gap = s(1)) {
        if (plan.waiting) {
            Btn("ブラウザでサインイン中", size = Big.S, tag = "plan-waiting", busy = true) {}
            Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = "キャンセル", tag = "plan-cancel") { plan.cancel() }
        } else if (account != null) {
            Icon("circle-user-round", Modifier.padding(end = s(1)), rem(1), C.mutedText)
            Txt(account, Modifier.weight(1f, false).testTag("plan-account"), lines = 1)
            Btn(icon = "chart-column", fill = Fill.Ghost, size = Big.S, tip = "使用量", tag = "plan-usage") { plan.usage() }
            Btn(icon = "log-out", fill = Fill.Ghost, size = Big.S, tip = "サインアウト", tag = "plan-out") { plan.signOut() }
        } else Plain("ChatGPT で続ける", tag = "plan-in") { plan.signIn() }
    }
}

fun masked(key: String) = if (key.length > 8) "••••" + key.takeLast(4) else "••••"

@Composable
private fun KeySetting(kept: String, optional: Boolean, own: Boolean, tip: String, drop: () -> Unit, keep: (String) -> Unit) {
    var text by remember { mutableStateOf("") }
    var editing by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    val blur = LocalFocusManager.current
    if (kept.isNotEmpty() && !editing) {
        Line(gap = s(1)) {
            Icon("key-round", Modifier.padding(end = s(1)), rem(1), C.mutedText)
            Txt(kept, Modifier.testTag("key-state"), lines = 1)
            Btn(icon = "pen", fill = Fill.Ghost, size = Big.S, tip = "API キーを変更", tag = "key-edit") { editing = true }
            if (own) Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = "API キーを削除", tag = "key-delete", run = drop)
        }
        return
    }
    val save = {
        if (text.isNotBlank()) {
            keep(text.trim())
            text = ""
            editing = false
            blur.clearFocus()
        }
    }
    LaunchedEffect(editing) { if (editing) focus.requestFocus() }
    Line(Modifier.widthIn(max = CONTROL), s(1)) {
        Entry(text, { text = it }, Modifier.weight(1f), if (optional) "任意" else "", tip, "key", small = true, secret = true, focus = focus, done = save)
        Btn(icon = "check", fill = Fill.Primary, size = Big.S, tip = "API キーを保存", tag = "key-save") { if (text.isBlank()) focus.requestFocus() else save() }
        if (editing) Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = "キャンセル", tag = "key-cancel") {
            text = ""
            editing = false
        }
    }
}

@Composable
private fun AgentSetting(m: Mobile, served: Served) {
    val remote = served.own.cwd != null
    val turn = { next: Boolean ->
        if (next != remote) {
            val saved = runCatching { m.connections.option(m.profile, served.id, m.services()) }.getOrNull()
            if (saved != null && (saved.cwd != null) == next) m.unsaved.remove("${served.id}.${m.profile}")
            else m.keep(served.row, Connection.make(served.row, next))
        }
    }
    Stack(Modifier.fillMaxWidth()) {
        if (served.kind == "agent") Wrap(gap = s(1)) {
            Ticked("端末内", !remote, "agent-local") { turn(false) }
            Ticked("WebSocket", remote, "agent-remote") { turn(true) }
        }
        if (remote) AgentServer(m, served) else AgentProgram(m, served)
    }
}

@Composable
private fun AgentProgram(m: Mobile, served: Served) {
    val name = served.own.endpoint.removePrefix(localAgent).substringBefore('/')
    val pick = { row: JSONObject -> m.keep(served.row, Connection("$localAgent${row.text("id")}/${row.text("hash")}", "default", provider = served.id)) }
    Plain(name.ifEmpty { "未選択" }, "square-terminal", tag = "agent-program", tip = "プログラム", wide = true, more = true) { at ->
        m.run {
            val rows = m.programRows()
            if (rows.isEmpty()) m.programs(pick)
            else m.layers.menu(at, rows.map { row -> Choice(row.text("id"), checked = row.text("id") == name) { pick(row) } } + listOf(
                Choice(kind = "line"), Choice("追加と削除", "settings") { m.programs(pick) },
            ))
        }
    }
}

@Composable
private fun AgentServer(m: Mobile, served: Served) {
    var url by remember { mutableStateOf(served.own.endpoint) }
    var folder by remember { mutableStateOf(served.own.cwd ?: "/") }
    var token by remember { mutableStateOf(served.own.token) }
    val save = {
        val place = url.trim()
        val moved = served.own.endpoint != place && served.own.token == token.trim()
        if (moved) token = ""
        val next = served.own.copy(endpoint = place, cwd = folder.trim(), token = token.trim(), model = served.own.model.ifEmpty { "default" })
        if (next != served.own) m.keep(served.row, next)
    }
    Stack(Modifier.fillMaxWidth()) {
        Lined("URL") { Entry(url, { url = it }, Modifier.fillMaxWidth(), "wss://", "サーバーの URL", "agent-url", small = true, kind = KeyboardType.Uri, leave = save, done = save) }
        Lined("作業フォルダ") { Entry(folder, { folder = it }, Modifier.fillMaxWidth(), "/", "作業フォルダ", "agent-folder", small = true, mono = true, leave = save, done = save) }
        Lined("トークン") { Entry(token, { token = it }, Modifier.fillMaxWidth(), "任意", "トークン", "agent-token", small = true, secret = true, leave = save, done = save) }
    }
}
