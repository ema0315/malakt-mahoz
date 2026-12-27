package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import org.json.JSONObject

@Composable
fun view(m: Mobile, ask: JSONObject, ready: JSONObject? = null, lost: () -> Unit = {}): JSONObject? {
    val key = ask.toString()
    var shown by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(key, m.stamp, m.profile) {
        try { shown = m.read(ask) }
        catch (cancelled: kotlinx.coroutines.CancellationException) { throw cancelled }
        catch (failure: Exception) {
            m.fail(failure.message ?: tr("読み込めませんでした"))
            lost()
        }
    }
    Awaited(shown != null || ready != null)
    return shown ?: ready
}

@Composable
fun steady(row: JSONObject): JSONObject {
    val held = remember { arrayOf(row) }
    if (held[0] !== row && held[0].toString() != row.toString()) held[0] = row
    return held[0]
}

fun Mobile.menuOf(at: Rect, of: String, vararg entries: Pair<String, Any?>, corner: Corner = Corner.TopLeft, more: List<Choice> = emptyList()) {
    run { layers.menu(at, more + choices(read(screen("menu", "of" to of, *entries)).rows("items")), corner) }
}

fun Mobile.choices(rows: List<JSONObject>, set: (JSONObject) -> Unit = {}): List<Choice> = rows.map { row ->
    Choice(
        row.text("name"), row.text("icon"),
        checked = if (row.has("checked")) row.optBoolean("checked") else null,
        kind = row.text("kind"), tint = row.text("tint").ifEmpty { null }?.let(::hex), danger = row.optBoolean("danger"),
        menu = if (row.has("menu")) choices(row.rows("menu"), set) else null,
    ) {
        row.optJSONObject("act")?.let { act(it) { done -> made(it.text("act"), done) } }
        row.optJSONObject("go")?.let { go(it) }
        row.optJSONObject("set")?.let(set)
    }
}

private fun Mobile.made(act: String, done: JSONObject) {
    if (act == "new_workspace" || act == "new_bot" || act == "new_person") naming = done.text("id")
    if (done.has("readPr") && !mirrored) readPr(done.text("readPr"))
}

fun Mobile.go(to: JSONObject, window: Window = this.window) {
    val id = to.text("id")
    when (to.text("go")) {
        "task" -> {
            window.menu = false
            window.comment = to.text("comment")
            window.task = id
        }
        "status" -> changeStatus(id)
        "copy" -> copy(to.text("text"), to.text("notice"))
        "delete_tasks" -> deleteTasks(to.strings("ids"), to.optBoolean("shared"))
        "paste_tasks" -> pasteTasks(window)
        "plugin" -> run { runPlugin(to.text("plugin"), to.text("command"), id) }
        "delete_workspace" -> deleteWorkspace(id)
        "move_workspace" -> moveWorkspace(id)
        "workspace_icon" -> spaceIcon(id)
        "rename_workspace", "rename_bot" -> {
            window.menu = true
            naming = id
        }
        "workspace_settings" -> spaceSettings(id)
        "rules" -> automation("rule", to.text("workspace"))
        "routines" -> automation("routine", to.text("workspace"))
        "schedules" -> automation("schedule", to.text("workspace"))
        "carry" -> {
            window.menu = false
            val own = if (window.place.kind == "bot") window.place.id else base.text("mainBotId")
            if (window.place.kind != "bot") openChat(own)
            carry(to.text("text"), own)
        }
        "chat" -> openChat(to.text("bot"), id, to.text("workspace"))
        "bot" -> if (to.optBoolean("here")) window.swap(Place("bot", id)) else window.go(Place("bot", id))
        "read_pr" -> readPr(id)
        "bot_settings" -> {
            window.go(Place("bot", id))
            talk(id, window).page = "bot"
        }
        "home" -> window.go(Place("home"))
        "close_task" -> window.task = ""
        "list" -> window.go(Place("list", to.text("scope")))
        "arrange" -> window.arrange(to.obj("set"), if (to.isNull("mine")) null else to.optBoolean("mine"))
        "dialog" -> openDialog(to.text("name"), id, window)
        "lock" -> if (lockEnabled) lock() else fail(tr("ロックが有効ではありません"))
        "lock_switch" -> if (lockEnabled != to.optBoolean("on")) switching = to.optBoolean("on")
        "app_icon" -> wear()
        "approve_plugin" -> askPlugin(id)
        "artifact" -> window.go(Place("artifact", id))
        "file" -> openFile(id, to.text("name"))
        "url" -> browse(to.text("url"))
        "pomodoro" -> window.go(Place("pomodoro"))
        "timer" -> window.go(Place("timer"))
    }
}

private fun Mobile.openDialog(name: String, id: String, window: Window) {
    when (name) {
        "people" -> settings("People")
        "customize" -> settings()
        "lock" -> settings("Security")
        "notices" -> notices()
        "keys" -> keys()
        "artifacts" -> artifacts()
        "workspace_settings" -> spaceSettings(id)
        "workspace_icon" -> spaceIcon(id)
        "ticket" -> tickets(id)
        "history" -> id.ifEmpty { window.task }.let { if (it.isEmpty()) fail(tr("変更履歴は、タスクを開いているときに出せます")) else history(it) }
    }
}

fun Mobile.pasteTasks(window: Window) {
    val lines = clipboard().lines().map { it.trim() }.filter { it.isNotEmpty() }
    if (lines.isEmpty()) return fail(tr("クリップボードに文字がありません"))
    val place = window.place
    act("paste", "scope" to if (place.kind == "list") place.id else "all", "lines" to lines)
}

suspend fun Mobile.runPlugin(plugin: String, command: String, target: String) {
    val values = json("id" to plugin, "command" to command, "export" to "command", "target" to target)
    val reply = send(native("plugin", "command" to "run", "values" to values))
    val notice = reply.text("notice")
    if (reply.text("copy").isEmpty()) say(notice.ifEmpty { tr("実行しました") }) else copy(reply.text("copy"), notice.ifEmpty { tr("コピーしました") })
    load()
}

fun Mobile.deleteTasks(ids: List<String>, shared: Boolean = false) {
    if (ids.isEmpty()) return
    val here = window.place.takeIf { it.kind == "list" && it.id !in setOf("all", "unfiled") }?.id
    val gone = {
        window.picked.removeAll(ids.toSet())
        for (window in windows) if (window.task in ids) window.task = ""
    }
    layers.dialog(tr("タスクを削除")) { layer ->
        Quiet(tr("{n} 件のタスクを削除します。元に戻せません。", "n" to ids.size), size = Size.SM)
        val linked = shared && here != null
        if (linked) Quiet(tr("ほかのワークスペースと同期しているタスクがあります。削除すると、すべてのワークスペースから消えます。"), size = Size.SM)
        Wrap(Modifier.fillMaxWidth(), s(2), end = true) {
            Btn(tr("キャンセル")) { layers.close(layer) }
            if (linked) Btn(tr("このワークスペースから外す")) {
                layers.close(layer)
                act("unlink_tasks", "ids" to ids, "workspace" to here) { gone() }
            }
            Btn(tr("削除する"), fill = Fill.Danger, tag = "confirm") {
                layers.close(layer)
                act("delete_tasks", "ids" to ids) { gone() }
            }
        }
    }
}

fun Mobile.deleteWorkspace(id: String) {
    val name = space(id)?.text("name") ?: return
    layers.confirm(tr("ワークスペースを削除"), tr("「{name}」と、そのサブワークスペースとタスクをすべて削除します。元に戻せません。", "name" to name), tr("削除する")) {
        act("delete_workspace", "id" to id)
    }
}

@Composable
fun PlaceRow(place: JSONObject, on: Boolean = false, check: Boolean = false, run: () -> Unit) = Row(
    Modifier.fillMaxWidth().press("place:${place.text("id")}", base = if (on && !check) C.accent else androidx.compose.ui.graphics.Color.Transparent, active = C.accent, corner = Round.md, run = run)
        .heightIn(min = u(34)).padding(start = s(2) + u(12) * place.optInt("depth"), end = s(2)),
    Arrangement.spacedBy(s(2)), androidx.compose.ui.Alignment.CenterVertically,
) {
    if (check) Tick(on)
    Icon(place.text("icon"), size = u(14), tint = tint(place.text("tint"), C.foreground))
    Txt(place.text("name"), Modifier.weight(1f), lines = 1)
}

fun Mobile.moveWorkspace(id: String) = layers.dialog(tr("ワークスペースを移動")) { layer ->
    val places = view(this@moveWorkspace, screen("places", "except" to listOf(id)))?.rows("rows") ?: return@dialog
    val parent = space(id)?.text("parent").orEmpty()
    Stack(gap = s(.5f)) {
        for (place in places) {
            val into = place.text("id")
            val top = place.isNull("id")
            PlaceRow(if (top) place.with("name" to tr("いちばん上"), "icon" to "layers") else place, into == parent) {
                layers.close(layer)
                act("place_workspace", "id" to id, "parent" to into.ifEmpty { null }, "at" to 0)
            }
        }
    }
}
