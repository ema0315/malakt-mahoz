package app.malakt.mobile

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject

private suspend fun treeFile(context: Context, tree: Uri, name: String): Uri = offMain {
    val columns = arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME)
    var id = DocumentsContract.getTreeDocumentId(tree)
    for (part in name.split('/')) {
        val inside = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
        id = context.contentResolver.query(inside, columns, null, null, null)?.use { rows ->
            var found: String? = null
            while (rows.moveToNext()) if (rows.getString(1) == part) found = rows.getString(0)
            found
        } ?: error(tr("{name} が見つかりません", "name" to name))
    }
    DocumentsContract.buildDocumentUriUsingTree(tree, id)
}

private suspend fun <T> Mobile.stagedPlugin(context: Context, tree: Uri, use: suspend (File) -> T): T {
    val root = File(cache, UUID.randomUUID().toString()).canonicalFile
    suspend fun copy(name: String) = offMain {
        val to = File(root, name).canonicalFile
        require(to.path.startsWith(root.path + "/")) { tr("plugin.toml にあるファイルの場所を開けません") }
        to.parentFile?.mkdirs()
        checkNotNull(context.contentResolver.openInputStream(treeFile(context, tree, name))).use { from -> to.outputStream().use { from.copyTo(it) } }
    }
    try {
        copy("plugin.toml")
        val files = send(native("plugin", "command" to "module_path", "values" to json("path" to root.absolutePath))).strings("files")
        for (file in files) copy(file.removePrefix("./"))
        return use(root)
    } finally { root.deleteRecursively() }
}

@Composable
fun Plugins(m: Mobile) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var catalog by remember(m.profile) { mutableStateOf<JSONObject?>(null) }
    var busy by remember { mutableStateOf(false) }
    var fault by remember { mutableStateOf("") }
    var renewing by remember { mutableStateOf("") }
    fun run(block: suspend () -> Unit) {
        if (busy || m.locked) return
        busy = true
        fault = ""
        scope.launch {
            try { block() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: tr("変更できませんでした") }
            finally { busy = false }
        }
    }
    suspend fun change(command: String, vararg values: Pair<String, Any?>): JSONObject? {
        val target = m.profile
        val reply = m.send(native("plugin", "command" to command, "values" to json(*values)), target)
        if (m.locked || m.profile != target) return null
        catalog = reply
        if (command == "list" || command == "fetch") return reply
        Words.load(m.getApplication())
        m.load()
        return reply
    }
    fun offer(reply: JSONObject) {
        val offer = reply.obj("offer")
        if (offer.length() == 0) return m.say(reply.text("notice"))
        val before = offer.text("before")
        val version = if (before.isEmpty()) offer.text("version") else "$before → ${offer.text("version")}"
        m.layers.dialog("${offer.text("name")} $version") { layer ->
            PluginOffer(m, layer, offer) {
                change("keep", "id" to offer.text("id"))?.let {
                    m.layers.close(layer)
                    m.say(it.text("notice"))
                }
            }
        }
    }
    fun askUrl() = m.layers.dialog(tr("URL から追加")) { layer ->
        PluginUrl(m, layer) { url, version ->
            val reply = change("fetch", "url" to url, "version" to version)
            if (reply != null && !layer.leaving) {
                m.layers.close(layer)
                offer(reply)
            }
        }
    }
    fun renew(id: String) {
        if (busy) return
        renewing = id
        run {
            try { change("fetch", "id" to id)?.let { withContext(Dispatchers.Main) { offer(it) } } }
            finally { renewing = "" }
        }
    }
    val folder = rememberLauncherForActivityResult(OpenDocumentTree()) { uri ->
        if (uri != null) run { m.stagedPlugin(context, uri) { change("install", "path" to it.absolutePath) } }
    }
    val zip = rememberLauncherForActivityResult(OpenDocument()) { uri -> if (uri != null) run { m.staged(uri) { change("install", "path" to it.absolutePath) } } }
    LaunchedEffect(m.profile) { run { change("list") } }
    Stack(Modifier.fillMaxWidth().testTag("plugins"), s(3)) {
        catalog?.let { shown ->
            Stack(Modifier.fillMaxWidth(), s(1)) {
                for (row in shown.rows("packages")) key(row.text("id")) {
                    PluginRow(m, shown, row, busy, renewing == row.text("id"), { renew(row.text("id")) }, { command -> run { change(command, "id" to row.text("id")) } }) { values, old ->
                        change("save", "id" to row.text("id"), "settings" to values.toString(), "original" to old.toString())
                    }
                }
                if (shown.rows("packages").isEmpty()) Quiet(tr("プラグインはありません。"), Modifier.padding(horizontal = s(2)), Size.SM)
            }
        }
        catalog?.strings("problems").orEmpty().forEach { Txt(it, color = C.danger) }
        if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("fault"), color = C.danger)
        Wrap {
            Btn(tr("読み直す"), "refresh-cw", tag = "plugins-reload", busy = busy) {
                run {
                    change("list")
                    m.say(tr("プラグインを読み直しました"))
                }
            }
            Btn(tr("追加"), "plus", tag = "plugin-add", enabled = !busy, more = true, place = { at ->
                m.layers.menu(at, listOf(
                    Choice("URL", "link") { askUrl() },
                    Choice(tr("フォルダー"), "folder-open") { folder.launch(null) },
                    Choice("ZIP", "file-archive") { zip.launch(arrayOf("application/zip", "application/x-zip-compressed")) },
                ))
            }) {}
        }
        val folders = catalog?.rows("folders").orEmpty()
        if (folders.isNotEmpty()) PluginFolders(folders, busy) { command, values -> run { change(command, *values) } }
    }
}

@Composable
private fun PluginFolders(folders: List<JSONObject>, busy: Boolean, change: (String, Array<Pair<String, Any?>>) -> Unit) = Stack(Modifier.fillMaxWidth().testTag("plugin-folders"), s(1)) {
    var path by remember(folders.size) { mutableStateOf("") }
    val add = { if (path.isNotBlank()) change("add_folder", arrayOf("path" to path.trim())) }
    FieldLabel(tr("PC のフォルダー"))
    for (folder in folders) key(folder.text("path")) {
        val at = folder.text("path")
        val standard = folder.text("from") == "default"
        val on = folder.optBoolean("on")
        Line(Modifier.fillMaxWidth().heightIn(min = s(8)), s(2)) {
            Txt(at, Modifier.weight(1f), color = if (on) C.foreground else C.mutedText, mono = true, lines = 1)
            if (standard) Quiet(tr("標準"), size = Size.XS, lines = 1)
            if (standard && !on) Btn(icon = "plus", fill = Fill.Ghost, size = Big.XS, tip = tr("追加"), tag = "plugin-default-add", enabled = !busy) { change("default_folder", arrayOf("on" to "true")) }
            else if (folder.text("from") != "env") Btn(icon = "x", fill = Fill.Ghost, size = Big.XS, tip = tr("外す"), tag = "plugin-folder-remove:$at", enabled = !busy) {
                if (standard) change("default_folder", arrayOf("on" to "false")) else change("remove_folder", arrayOf("path" to at))
            }
        }
    }
    Line(Modifier.fillMaxWidth(), s(1)) {
        Entry(path, { path = it }, Modifier.weight(1f), "~/", tr("フォルダーを追加"), "plugin-folder-path", mono = true, small = true, done = add)
        Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = tr("フォルダーを追加"), tag = "plugin-folder-add", enabled = path.isNotBlank() && !busy, run = add)
    }
}

@Composable
private fun PluginRow(m: Mobile, catalog: JSONObject, row: JSONObject, busy: Boolean, renewing: Boolean, renew: () -> Unit, change: (String) -> Unit, save: suspend (JSONObject, JSONObject) -> Unit) {
    val id = row.text("id")
    val name = row.text("name")
    Tucked(Modifier.padding(horizontal = s(2)), head = {
        Icon("puzzle", size = rem(1), tint = C.mutedText)
        Txt(name, Modifier.weight(1f, false), lines = 1)
        Quiet(row.text("version"), size = Size.SM, lines = 1)
        if (row.text("changed").isNotEmpty()) {
            var bounds by remember { mutableStateOf(Rect.Zero) }
            val tell = { m.layers.tip(row.text("changed"), bounds) }
            Txt(tr("変更あり"), Modifier.keep { bounds = it }.tap(tag = "plugin-changed:$id", hold = tell, more = "", run = tell), Size.SM, C.danger, lines = 1)
        }
    }) {
        Line(gap = s(2)) {
            if (row.rows("fields").isNotEmpty()) Btn(icon = "sliders-horizontal", fill = Fill.Ghost, size = Big.XS, tip = tr("{name} の設定", "name" to name), tag = "plugin-settings:$id") {
                m.layers.dialog(tr("{name} の設定", "name" to name)) { PluginSettings(m, row, save) }
            }
            if (row.optBoolean("online")) Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.XS, tip = tr("更新"), tag = "plugin-update:$id", enabled = !busy || renewing, busy = renewing, run = renew)
            Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.XS, tip = tr("{name} の操作", "name" to name), tag = "plugin-menu:$id", place = { at ->
                m.layers.menu(at, buildList {
                    for (command in row.rows("commands").filter { it.text("export") == "command" && it.text("on") == "workspace" }) add(Choice(command.text("name"), lineIcon(command)) {
                        m.layers.dialog(command.text("name")) { layer -> PluginRun(m, layer, catalog, row, command) }
                    })
                    add(Choice(tr("詳細"), "info") {
                        m.layers.dialog("$name ${row.text("version")}") { Stack(Modifier.fillMaxWidth().testTag("plugin-about"), s(4)) { PluginAbout(row) } }
                    })
                    if (id == "bundled") return@buildList
                    add(Choice(kind = "line"))
                    add(Choice(tr("削除"), "trash", danger = true) {
                        m.layers.confirm(tr("プラグインを削除"), tr("「{name}」と設定を削除します。元に戻せません。", "name" to name), tr("削除する")) { change("remove") }
                    })
                })
            }) {}
        }
        OnOff(row.optBoolean("enabled"), name, "plugin-switch:$id", !busy) { on ->
            if (!on) change("disable")
            else m.approvePlugin(row) { change("enable") }
        }
    }
}

private fun Mobile.approvePlugin(row: JSONObject, enable: () -> Unit) = layers.dialog("${row.text("name")} ${row.text("version")}") { layer ->
    Stack(Modifier.fillMaxWidth(), s(4)) {
        PluginAbout(row)
        Foot {
            Btn(tr("キャンセル"), fill = Fill.Ghost, tag = "plugin-approve-cancel") { layers.close(layer) }
            Btn(tr("有効にする"), "puzzle", fill = Fill.Primary, tag = "plugin-approve") {
                layers.close(layer)
                enable()
            }
        }
    }
}

fun Mobile.askPlugin(id: String) = run {
    val shown = send(native("plugin", "command" to "list", "values" to json()))
    val row = shown.rows("packages").firstOrNull { it.text("id") == id } ?: error(tr("プラグインが見つかりません"))
    approvePlugin(row) {
        run {
            send(native("plugin", "command" to "enable", "values" to json("id" to id)))
            Words.load(getApplication())
            load()
        }
    }
}

@Composable
private fun PluginUrl(m: Mobile, layer: Layer, fetch: suspend (String, String) -> Unit) {
    var url by remember { mutableStateOf("") }
    var version by remember { mutableStateOf("") }
    var fault by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    fun run() {
        if (busy || url.isBlank()) return
        busy = true
        fault = ""
        m.scope.launch {
            try { fetch(url.trim(), version.trim()) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: tr("変更できませんでした") }
            finally { busy = false }
        }
    }
    layer.Holds(url.isNotEmpty() || version.isNotEmpty())
    Stack(Modifier.fillMaxWidth(), s(3)) {
        Stack(Modifier.fillMaxWidth(), s(1)) {
            FieldLabel("URL")
            Entry(url, { url = it }, Modifier.fillMaxWidth(), "https://", "URL", "plugin-url", kind = KeyboardType.Uri, done = ::run)
        }
        Stack(Modifier.fillMaxWidth(), s(1)) {
            FieldLabel(tr("バージョン"))
            Entry(version, { version = it }, Modifier.fillMaxWidth(), tr("最新"), tr("バージョン"), "plugin-version", kind = KeyboardType.Uri, done = ::run)
        }
        if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("fault"), color = C.danger)
        Foot {
            Btn(tr("キャンセル"), fill = Fill.Ghost, tag = "plugin-url-cancel") { m.layers.close(layer) }
            Btn(tr("取得"), "download", fill = Fill.Primary, tag = "plugin-url-fetch", enabled = url.isNotBlank(), busy = busy, run = ::run)
        }
    }
}

@Composable
private fun PluginOffer(m: Mobile, layer: Layer, offer: JSONObject, keep: suspend () -> Unit) {
    var fault by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    Stack(Modifier.fillMaxWidth(), s(4)) {
        Line(Modifier.fillMaxWidth().testTag("plugin-warning").clip(RoundedCornerShape(Round.md)).background(C.warning.copy(alpha = .16f)).padding(s(3)), s(2)) {
            Icon("triangle-exclamation-point", size = rem(1), tint = C.warning)
            Txt(tr("ネット上のプラグインです。入手元を信頼できるときだけ追加してください"), Modifier.weight(1f))
        }
        Stack(Modifier.fillMaxWidth(), s(2)) {
            PluginLine("link", offer.text("url"), mono = true)
            if (offer.text("landed").isNotEmpty()) PluginLine("corner-down-right", offer.text("landed"), mono = true)
            PluginLine("tag", offer.text("revision"), mono = true)
        }
        if (offer.text("description").isNotEmpty()) Txt(offer.text("description"))
        PluginLines(offer)
        if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("fault"), color = C.danger)
        Foot {
            Btn(tr("キャンセル"), fill = Fill.Ghost, tag = "plugin-keep-cancel") { m.layers.close(layer) }
            Btn(if (offer.text("before").isEmpty()) tr("追加する") else tr("更新する"), "puzzle", fill = Fill.Primary, tag = "plugin-keep", busy = busy) {
                if (busy || m.locked) return@Btn
                busy = true
                fault = ""
                m.scope.launch {
                    try { keep() }
                    catch (cancelled: CancellationException) { throw cancelled }
                    catch (failure: Exception) { fault = failure.message ?: tr("変更できませんでした") }
                    finally { busy = false }
                }
            }
        }
    }
}

@Composable
private fun PluginAbout(row: JSONObject) {
    if (row.text("description").isNotEmpty()) Txt(row.text("description"))
    PluginLines(row)
    if (row.text("folder").isNotEmpty()) Txt(row.text("folder"), size = Size.XS, color = C.mutedText, mono = true)
}

@Composable
internal fun Tucked(modifier: Modifier = Modifier, head: @Composable RowScope.() -> Unit, tail: @Composable RowScope.() -> Unit) =
    Shared(s(2), roomy(u(96)), modifier.fillMaxWidth().heightIn(min = u(36)), head, tail, s(2))

private fun lineIcon(command: JSONObject) = when (command.text("export")) {
    "command" -> "mouse-pointer-click"
    "field" -> "file-text"
    "column" -> "columns-3"
    "tool" -> "wrench"
    else -> "puzzle"
}

private fun told(command: JSONObject) = when (command.text("export")) {
    "field" -> tr("タスクの詳細に欄「{name}」", "name" to command.text("name"))
    "column" -> tr("タスクの一覧に列「{name}」", "name" to command.text("name"))
    "tool" -> tr("AI と MCP にツール「{name}」", "name" to command.text("id"))
    else -> tr("{place}のメニューに「{name}」", "place" to if (command.text("on") == "workspace") tr("ワークスペース") else tr("タスク"), "name" to command.text("name"))
}

@Composable
private fun PluginLines(plugin: JSONObject, commands: Boolean = true) = Stack(Modifier.fillMaxWidth(), s(2)) {
    if (commands) for (row in plugin.rows("extras")) PluginLine(row.text("icon"), row.text("name"))
    for (row in plugin.rows("permissions")) PluginLine(if (row.text("id").startsWith("net:")) "globe" else if (row.text("id") == "write") "pencil" else "eye", row.text("name"), added = row.optBoolean("added"))
    if (commands) for (row in plugin.rows("commands")) PluginLine(lineIcon(row), told(row))
}

@Composable
private fun PluginLine(icon: String, text: String, mono: Boolean = false, added: Boolean = false) = Line(Modifier.fillMaxWidth()) {
    val color = if (added) C.danger else ink()
    Icon(icon, size = rem(1), tint = C.mutedText)
    Txt(text, Modifier.weight(1f), color = color, mono = mono)
    if (added) Txt(tr("追加", "permission"), color = color, lines = 1)
}

@Composable
private fun PluginSettings(m: Mobile, plugin: JSONObject, save: suspend (JSONObject, JSONObject) -> Unit) {
    val turn = remember { Mutex() }
    var kept by remember { mutableStateOf(plugin.obj("settings")) }
    var values by remember { mutableStateOf(kept) }
    var fault by remember { mutableStateOf("") }
    fun put(id: String, value: Any) {
        val next = values.with(id to value)
        values = next
        m.scope.launch {
            turn.withLock {
                try {
                    save(next, kept)
                    kept = next
                    fault = ""
                } catch (cancelled: CancellationException) { throw cancelled }
                catch (failure: Exception) {
                    values = kept
                    fault = failure.message ?: tr("保存できませんでした")
                }
            }
        }
    }
    Stack(Modifier.fillMaxWidth()) {
        for (field in plugin.rows("fields")) key(field.text("id")) {
            val id = field.text("id")
            val name = field.text("name")
            Line(Modifier.fillMaxWidth().heightIn(min = 32.dp), s(3)) {
                Txt(name, Modifier.weight(1f))
                if (field.optBoolean("toggle")) OnOff(values.optBoolean(id), name, "plugin-field:$id") { put(id, it) }
                else if (field.strings("options").isNotEmpty()) Plain(values.text(id), "chevron-down", tag = "plugin-field:$id", tip = name) { at ->
                    m.layers.menu(at, field.strings("options").map { option -> Choice(option, checked = option == values.text(id)) { put(id, option) } })
                }
                else Typed(values.text(id), Modifier.width(240.dp), tip = name, tag = "plugin-field:$id") { put(id, it) }
            }
        }
    }
    if (fault.isNotEmpty()) Txt(fault, color = C.danger)
}

@Composable
private fun PluginRun(m: Mobile, layer: Layer, catalog: JSONObject, plugin: JSONObject, command: JSONObject) {
    val scope = rememberCoroutineScope()
    var target by remember { mutableStateOf("") }
    var output by remember { mutableStateOf("") }
    var fault by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    val rows = catalog.rows("workspace")
    Stack(Modifier.fillMaxWidth(), s(3)) {
        PluginLines(plugin, false)
        Select(
            rows.firstOrNull { it.text("id") == target }?.text("name") ?: tr("未選択"), Modifier.fillMaxWidth(), "plugin-target",
            tr("ワークスペース"), "folder",
        ) { at -> m.layers.menu(at, rows.map { row -> Choice(row.text("name"), checked = row.text("id") == target) { target = row.text("id") } }) }
        if (output.isNotEmpty()) {
            val scroll = rememberScrollState()
            Box(Modifier.fillMaxWidth().heightIn(max = 220.dp).clip(RoundedCornerShape(Round.md)).background(C.muted).fadingBar(scroll).verticalScroll(scroll).padding(s(2))) {
                SelectionContainer { Txt(output, size = Size.XS, mono = true) }
            }
        }
        if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("fault"), color = C.danger)
        Foot {
            if (output.isNotEmpty()) Btn(tr("コピー"), "copy", fill = Fill.Ghost, tag = "plugin-copy") { m.copy(output, tr("コピーしました")) }
            Btn(tr("実行"), "play", fill = Fill.Primary, tag = "plugin-run", enabled = target.isNotEmpty(), busy = busy) {
                busy = true
                fault = ""
                output = ""
                scope.launch {
                    try {
                        val values = json("id" to plugin.text("id"), "command" to command.text("id"), "export" to command.text("export"), "target" to target)
                        output = m.send(native("plugin", "command" to "run", "values" to values)).text("output")
                        if (output.isEmpty()) m.say(tr("実行しました"))
                        m.load()
                    } catch (cancelled: CancellationException) { throw cancelled }
                    catch (failure: Exception) { fault = failure.message ?: tr("実行できませんでした") }
                    finally { busy = false }
                }
            }
        }
    }
}

@Composable
fun PluginFields(m: Mobile, id: String, plugin: JSONObject) {
    var busy by remember { mutableStateOf("") }
    Stack(Modifier.fillMaxWidth(), s(2)) {
        for (field in plugin.rows("fields")) key(field.text("id")) {
            Stack(Modifier.fillMaxWidth(), s(1)) {
                FieldLabel(field.text("name"))
                val fault = field.text("fault")
                if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("field-fault"), color = C.danger)
                else view(m, screen("prose", "text" to field.text("markdown")))?.let { Prose(m, it.rows("blocks"), Modifier.fillMaxWidth()) }
            }
        }
        if (plugin.rows("actions").isNotEmpty()) Wrap {
            for (action in plugin.rows("actions")) {
                val name = action.text("id")
                Btn(action.text("name"), "puzzle", size = Big.S, tag = "plugin-action:$name", enabled = busy.isEmpty(), busy = busy == name) {
                    busy = name
                    m.run {
                        try {
                            val values = json("id" to plugin.text("id"), "command" to name, "export" to "command", "target" to id)
                            val reply = m.send(native("plugin", "command" to "run", "values" to values))
                            val notice = reply.text("notice")
                            if (reply.text("copy").isEmpty()) m.say(notice.ifEmpty { tr("実行しました") }) else m.copy(reply.text("copy"), notice.ifEmpty { tr("コピーしました") })
                            m.load()
                        } finally { busy = "" }
                    }
                }
            }
        }
    }
}
