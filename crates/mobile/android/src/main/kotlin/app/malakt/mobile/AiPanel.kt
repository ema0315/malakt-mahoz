package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.runtime.snapshots.SnapshotStateMap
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
        "service" -> Plain(served.name, tag = "service", tip = name, wide = true, more = true, mark = served.mark) { at ->
            m.layers.popup(at) { layer ->
                ServicePick(m, served.id) {
                    m.layers.close(layer)
                    m.choose(it, seat)
                }
            }
        }
        "model" -> Plain(m.modelName(served.own, served.model), tag = "model", tip = name, wide = true, more = true, busy = m.listed(served.own)?.busy == true) { at ->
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
                "server" -> if (m.mirrored) ServerPick(row.text("value"), name, "text:AiServer", row.rows("servers"), row.optBoolean("busy"), row.text("fault"), { m.put(row, row.text("value")) }) { m.put(row, it) }
                else ServerSetting(m, served, name)
                "plan" -> PlanSetting(m.plan, if (m.mirrored) row.text("text").ifEmpty { null } else m.plan.account)
                "key" -> if (m.mirrored) KeySetting("${served.id}.${m.profile}", row.text("text"), !row.optBoolean("needed"), row.optBoolean("own"), name, { m.put(row, "") }) { m.put(row, it) }
                else KeySetting("${served.id}.${m.profile}", served.own.token.let { if (it.isEmpty()) "" else masked(it) }, served.kind != "api", true, name, { m.dropKey(served) }) { m.keep(served.row, served.own.copy(token = it)) }
                else -> {}
            }
        }
    }
}

@Composable
private fun Depths(m: Mobile, seat: Seat, served: Served) {
    val depths = m.depths(served)
    Stack(gap = s(1.5f)) {
        if (depths.isNotEmpty()) Wrap(gap = s(1)) { for ((id, label) in depths) Ticked(label, id == served.effort, "effort:$id") { seat.effort(id) } }
        for (knob in m.knobs(served)) Wrap(gap = s(1)) {
            for (choice in knob.rows("choices")) {
                val id = choice.text("id")
                Ticked(choice.text("name"), id == knob.text("value"), "${knob.text("id")}:$id") { seat.param(knob.text("id"), id) }
            }
        }
    }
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
    Plain(if (now.isEmpty()) tr("今のモデル") else m.modelName(served.own, now), modifier = Modifier.widthIn(max = CONTROL), tag = "coordinator", tip = row.text("name"), more = true) { at ->
        val all = m.models(served.own)
        val shown = all.filter { it.optBoolean("listed") || it.text("id") == now }.ifEmpty { all }
        m.layers.menu(at, listOf(Choice(tr("今のモデル"), checked = now.isEmpty()) { m.put(row, "") }) + shown.map { model ->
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
        Txt(tr("「{name}」を本当に削除していいですか？", "name" to served.name))
        Btn(tr("キャンセル"), fill = Fill.Ghost, size = Big.S) { removing = false }
        Btn(tr("削除"), fill = Fill.Danger, size = Big.S, tag = "custom-remove-yes") {
            m.forget(served.row)
            m.fitting = ""
            name = ""
            url = Connection.make(served.row).endpoint
            removing = false
        }
    }
    else Stack(Modifier.fillMaxWidth()) {
        Line(Modifier.fillMaxWidth(), s(1)) {
            Entry(name, { name = it }, Modifier.weight(1f), tr("名前"), tag = "custom-name", small = true, leave = save, done = save)
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = tr("サービスを削除"), tag = "custom-remove") { removing = true }
        }
        Entry(url, { url = it }, Modifier.fillMaxWidth(), "https://", tr("接続先"), "custom-url", small = true, kind = KeyboardType.Uri, leave = save, done = save)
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
        Txt(tr("「{name}」を本当に削除していいですか？", "name" to row.text("name")))
        Btn(tr("キャンセル"), fill = Fill.Ghost, size = Big.S) { removing = false }
        Btn(tr("削除"), fill = Fill.Danger, size = Big.S, tag = "custom-remove-yes") {
            m.put(row, "")
            m.fitting = ""
        }
    }
    else Stack(Modifier.fillMaxWidth()) {
        Wrap(gap = s(1)) {
            for (shape in row.rows("shapes")) Ticked(shape.text("name"), shape.text("id") == row.text("shape"), "custom-shape:${shape.text("id")}") { save(shape.text("id")) }
        }
        Line(Modifier.fillMaxWidth(), s(1)) {
            Entry(name, { name = it }, Modifier.weight(1f), tr("名前"), tag = "custom-name", small = true, leave = leave, done = leave)
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = tr("サービスを削除"), tag = "custom-remove") { removing = true }
        }
        Entry(url, { url = it }, Modifier.fillMaxWidth(), row.text("hint"), tr("接続先"), "custom-url", small = true, kind = KeyboardType.Uri, leave = leave, done = leave)
    }
}

@Composable
private fun ServerSetting(m: Mobile, served: Served, tip: String) {
    val own = served.own
    var found by remember { mutableStateOf(JSONObject()) }
    var busy by remember { mutableStateOf(false) }
    val search = { first: Connection ->
        if (!busy) {
            busy = true
            val target = m.profile
            m.run {
                try {
                    var now = first
                    do {
                        val asked = now
                        found = m.send(native("local_servers", "values" to asked.json().with("provider" to served.id)), target)
                        if (target != m.profile) return@run
                        now = m.connection(served.row)
                    } while (now.endpoint != asked.endpoint)
                    if (now.endpoint.isEmpty() && found.text("url").isNotEmpty()) m.keep(served.row, now.copy(endpoint = found.text("url"), token = if (found.optBoolean("away")) "" else now.token))
                    else m.listModels(now, true)
                } finally { busy = false }
            }
        }
    }
    val lan = rememberLan()
    LaunchedEffect(Unit) { if (own.endpoint.isEmpty()) lan { search(own) } }
    val listed = m.listed(own)
    ServerPick(
        own.endpoint, tip, "server-url", found.rows("servers"), busy || listed?.busy == true,
        if (own.endpoint.isEmpty()) found.text("fault") else listed?.fault.orEmpty(), { lan { search(own) } },
    ) { place ->
        val next = if (place == own.endpoint) own else own.copy(endpoint = place, token = "")
        if (next != own) m.keep(served.row, next)
        lan { search(next) }
    }
}

@Composable
private fun ServerPick(value: String, tip: String, tag: String, servers: List<JSONObject>, busy: Boolean, fault: String, search: () -> Unit, put: (String) -> Unit) {
    var url by remember(value) { mutableStateOf(value) }
    val save = { if (url.trim() != value) put(url.trim()) }
    Stack(Modifier.fillMaxWidth()) {
        Line(Modifier.fillMaxWidth(), s(1)) {
            Entry(url, { url = it }, Modifier.weight(1f), tr("自動で探す"), tip, tag, small = true, kind = KeyboardType.Uri, leave = save, done = save)
            Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = tr("探し直す"), tag = "server-search", busy = busy, run = search)
        }
        if (servers.isNotEmpty()) Wrap(gap = s(1)) {
            for (server in servers) {
                val id = server.text("id")
                Ticked(server.text("name"), id == value || value.isEmpty() && server.optBoolean("on"), "server:$id") { put(id) }
            }
        }
        if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("server-fault"), Size.XS, C.danger)
    }
}

@Composable
private fun PlanSetting(plan: Plan, account: String?) {
    Line(gap = s(1)) {
        if (plan.waiting) {
            Btn(tr("ブラウザでサインイン中"), size = Big.S, tag = "plan-waiting", busy = true) {}
            Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("キャンセル"), tag = "plan-cancel") { plan.cancel() }
        } else if (account != null) {
            Icon("circle-user-round", Modifier.padding(end = s(1)), rem(1), C.mutedText)
            Txt(account, Modifier.weight(1f, false).testTag("plan-account"), lines = 1)
            Btn(icon = "chart-column", fill = Fill.Ghost, size = Big.S, tip = tr("使用量"), tag = "plan-usage") { plan.usage() }
            Btn(icon = "log-out", fill = Fill.Ghost, size = Big.S, tip = tr("サインアウト"), tag = "plan-out") { plan.signOut() }
        } else Plain(tr("ChatGPT で続ける"), tag = "plan-in") { plan.signIn() }
    }
}

fun masked(key: String) = if (key.length > 8) "••••" + key.takeLast(4) else "••••"

val LocalUnsent = staticCompositionLocalOf<SnapshotStateMap<String, String>> { error("unsent") }

@Composable
private fun KeySetting(slot: String, kept: String, optional: Boolean, own: Boolean, tip: String, drop: () -> Unit, keep: (String) -> Unit) {
    val unsent = LocalUnsent.current
    val text = unsent[slot].orEmpty()
    var editing by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    val blur = LocalFocusManager.current
    if (kept.isNotEmpty() && !editing && text.isEmpty()) {
        Line(gap = s(1)) {
            Icon("key-round", Modifier.padding(end = s(1)), rem(1), C.mutedText)
            Txt(kept, Modifier.testTag("key-state"), lines = 1)
            Btn(icon = "pen", fill = Fill.Ghost, size = Big.S, tip = tr("API キーを変更"), tag = "key-edit") { editing = true }
            if (own) Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = tr("API キーを削除"), tag = "key-delete", run = drop)
        }
        return
    }
    val save = {
        if (text.isNotBlank()) {
            keep(text.trim())
            unsent.remove(slot)
            editing = false
            blur.clearFocus()
        }
    }
    LaunchedEffect(editing) { if (editing) focus.requestFocus() }
    Line(Modifier.widthIn(max = CONTROL), s(1)) {
        Entry(text, { unsent[slot] = it }, Modifier.weight(1f), if (optional) tr("任意") else "", tip, "key", small = true, secret = true, focus = focus, done = save)
        Btn(icon = "check", fill = Fill.Primary, size = Big.S, tip = tr("API キーを保存"), tag = "key-save") { if (text.isBlank()) focus.requestFocus() else save() }
        if (kept.isNotEmpty()) Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("キャンセル"), tag = "key-cancel") {
            unsent.remove(slot)
            editing = false
        }
    }
}
