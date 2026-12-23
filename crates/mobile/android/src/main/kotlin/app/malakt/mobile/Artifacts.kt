package app.malakt.mobile

import android.util.Base64
import android.view.ViewOutlineProvider
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.viewinterop.AndroidView
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
private fun downloads(m: Mobile): (String) -> Unit {
    var wanted by remember { mutableStateOf<JSONObject?>(null) }
    val pick = rememberLauncherForActivityResult(CreateDocument("application/zip")) { uri ->
        val values = wanted
        if (uri != null && values != null) m.export(uri, native("bundle", "id" to values.text("id"), "stamp" to values.text("stamp")))
        wanted = null
    }
    return { id ->
        m.run {
            val values = m.send(native("edit", "kind" to "artifact", "id" to id)).obj("values").with("id" to id)
            wanted = values
            pick.launch(values.text("title") + ".zip")
        }
    }
}

private fun Mobile.deleteArtifact(id: String, title: String, then: () -> Unit = {}) =
    layers.confirm("アーティファクトを削除", "「$title」を削除します。元に戻せません。", "削除する") { act("delete_artifact", "id" to id) { then() } }

fun Mobile.artifacts() = layers.dialog("アーティファクト", u(560)) { layer -> Shelf(this@artifacts, layer) }

fun Mobile.editArtifact(id: String, fresh: Boolean = false, listed: Boolean = false) {
    val back = { if (listed) artifacts() }
    layers.dialog("アーティファクトを編集", u(820), leave = { back(); true }) { layer ->
        Editor(this@editArtifact, id, fresh) {
            layers.close(layer)
            it?.let { place -> window.go(place) } ?: back()
        }
    }
}

@Composable
private fun Shelf(m: Mobile, layer: DialogLayer) {
    val list = view(m, screen("artifacts")) ?: return
    val scroll = rememberScrollState()
    val download = downloads(m)
    fun edit(id: String, fresh: Boolean = false) {
        m.layers.close(layer)
        m.editArtifact(id, fresh, true)
    }
    Foot {
        Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = "アーティファクトを作る", tag = "add-artifact", place = { at ->
            m.layers.menu(at, list.rows("kinds").map { kind ->
                Choice(kind.text("name"), kind.text("icon")) { m.act("new_artifact", "task" to null, "kind" to kind.text("id")) { edit(it.text("id"), true) } }
            })
        }) {}
    }
    if (list.rows("rows").isEmpty()) Quiet(list.text("empty"), size = Size.SM)
    Stack(Modifier.fillMaxWidth().heightIn(max = u(460)).fadingBar(scroll).verticalScroll(scroll).testTag("artifacts"), s(1)) {
        for (row in list.rows("rows")) key(row.text("id")) {
            ArtifactRow(m, row, download, { edit(row.text("id")) }) {
                m.layers.close(layer)
                m.window.go(Place("artifact", row.text("id")))
            }
        }
    }
}

@Composable
private fun ArtifactRow(m: Mobile, row: JSONObject, download: (String) -> Unit, edit: () -> Unit, open: () -> Unit) {
    val id = row.text("id")
    val title = row.text("title")
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Line(
        Modifier.fillMaxWidth().keep { bounds = it }.press("artifact:$id", title, active = C.secondaryHover, corner = Round.md, hold = {
            m.layers.menu(bounds, listOf(
                Choice("開く", "external-link", run = open), Choice("編集", "pencil", run = edit), Choice("ダウンロード", "file-down") { download(id) },
                Choice(kind = "line") {}, Choice("削除", "trash", danger = true) { m.deleteArtifact(id, title) },
            ))
        }, run = open).padding(s(2)),
    ) {
        Icon(row.text("icon"), size = rem(.875f), tint = C.mutedText)
        Stack(Modifier.weight(1f), s(.5f)) {
            Txt(title, lines = 1)
            Quiet(row.text("meta"), lines = 1)
        }
        Line(gap = s(.5f)) {
            Btn(icon = "pencil", fill = Fill.Ghost, size = Big.XS, tip = "編集", tag = "edit:$id", run = edit)
            Btn(icon = "file-down", fill = Fill.Ghost, size = Big.XS, tip = "ダウンロード", tag = "download:$id") { download(id) }
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.XS, tip = "削除", tag = "delete:$id") { m.deleteArtifact(id, title) }
        }
    }
}

private class Document(private val m: Mobile, private val id: String) {
    private val key = "artifact:$id"
    var form by mutableStateOf<JSONObject?>(null)
    var values by mutableStateOf(emptyMap<String, String>())
    var shown by mutableStateOf<JSONObject?>(null)
    var scripts by mutableStateOf(false)
    var fault by mutableStateOf("")
    private var folder: File? = null

    fun choices(key: String) = form?.rows("fields")?.firstOrNull { it.text("id") == key }?.rows("choices").orEmpty()
    fun name(key: String) = choices(key).firstOrNull { it.text("id") == values[key].orEmpty() }?.text("name").orEmpty()
    fun set(name: String, value: String) {
        values = values + (name to value)
    }
    fun write(name: String, value: String) {
        set(name, value)
        m.drafts[key] = JSONObject(values).toString()
    }
    fun forget() {
        m.drafts[key] = ""
    }
    val parts get() = values["parts"].orEmpty().split(",").filter { it.isNotEmpty() }

    suspend fun read(kept: String = "") {
        val next = m.send(native("edit", "kind" to "artifact", "id" to id))
        val saved = JSONObject(kept.ifEmpty { "{}" })
        values = next.map("values") + saved.keys().asSequence().associateWith(saved::getString)
        form = next
    }

    suspend fun resume() = read(m.drafts[key])

    suspend fun save() {
        set("version", "")
        m.save(form ?: return, values)
        forget()
    }

    suspend fun draw() {
        val made = File(m.cache, UUID.randomUUID().toString())
        try {
            val page = m.send(native("preview", "id" to id, "values" to values, "cache" to made.absolutePath))
            folder?.deleteRecursively()
            folder = made
            shown = page.with("cache" to made.absolutePath)
            fault = ""
        } catch (failure: Exception) {
            made.deleteRecursively()
            throw failure
        }
    }

    fun leave() {
        folder?.deleteRecursively()
        folder = null
    }
}

@Composable
fun ArtifactPage(m: Mobile, window: Window, id: String) {
    val page = remember(id, m.profile) { Document(m, id) }
    val download = downloads(m)
    var fault by remember(page) { mutableStateOf("") }
    fun leave() {
        if (!window.move(true)) window.go(Place())
    }
    suspend fun load() {
        try {
            page.read()
            page.draw()
            window.entitle(Place("artifact", id), page.values["title"].orEmpty())
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            fault = failure.message ?: "読み込めませんでした"
        }
    }
    val pick = rememberLauncherForActivityResult(OpenMultipleDocuments()) { uris ->
        m.run {
            for (uri in uris) {
                val stamp = m.send(native("edit", "kind" to "artifact", "id" to id)).obj("values").text("stamp")
                m.staged(uri) { m.send(native("add_asset", "id" to id, "path" to it.absolutePath, "stamp" to stamp)) }
            }
            m.load()
        }
    }
    LaunchedEffect(m.stamp, page) { load() }
    LaunchedEffect(fault, window.place) {
        if (fault.isEmpty() || window.place != Place("artifact", id)) return@LaunchedEffect
        m.fail(fault)
        fault = ""
        if (page.form == null) leave()
    }
    DisposableEffect(page) { onDispose { page.leave() } }
    fun choose(version: String) {
        page.set("version", version)
        m.run { page.draw() }
    }
    Column(Modifier.fillMaxSize().foot().testTag("artifact-page")) {
        Line(Modifier.fillMaxWidth().heightIn(min = u(30)).bottomLine().padding(horizontal = s(1)), s(.5f)) {
            val task = page.values["task"].orEmpty()
            Box(Modifier.weight(1f)) {
                if (task.isNotEmpty()) Btn(page.name("task"), "list-todo", fill = Fill.Ghost, size = Big.S, tag = "artifact-task") { m.go(json("go" to "task", "id" to task)) }
            }
            Btn(icon = "pencil", fill = Fill.Ghost, size = Big.S, tip = "編集", tag = "edit-artifact") { m.editArtifact(id) }
            Btn(icon = "history", fill = Fill.Ghost, size = Big.S, tip = "版の履歴", place = { at ->
                m.layers.menu(at, page.choices("version").map { row ->
                    Choice(row.text("name").takeIf { row.text("id").isNotEmpty() } ?: "今の版", checked = row.text("id") == page.values["version"]) { choose(row.text("id")) }
                })
            }) {}
            Btn(icon = "paperclip", fill = Fill.Ghost, size = Big.S, tip = "ファイルを追加") { pick.launch(arrayOf("*/*")) }
            Btn(icon = "play", fill = Fill.Ghost, size = Big.S, tip = "スクリプトを実行", on = page.scripts) { page.scripts = !page.scripts }
            Btn(icon = "file-down", fill = Fill.Ghost, size = Big.S, tip = "ダウンロード") { download(id) }
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = "削除") { m.deleteArtifact(id, page.values["title"].orEmpty()) { leave() } }
        }
        if (page.values["version"].orEmpty().isNotEmpty()) Line(Modifier.fillMaxWidth().bottomLine().padding(s(2), s(1)), s(1)) {
            Quiet(page.name("version"), Modifier.weight(1f), lines = 1)
            Btn("この版に戻す", "rotate-ccw", fill = Fill.Ghost, size = Big.S, tag = "restore-version") {
                m.run {
                    m.send(native("restore", "id" to id, "n" to page.values["version"]?.toLongOrNull(), "stamp" to page.values["stamp"]))
                    m.load()
                }
            }
            RemoveX("今の版を表示") { choose("") }
        }
        page.shown?.let { Paper(it, page.scripts, Modifier.fillMaxWidth().weight(1f)) }
    }
}

@Composable
private fun Editor(m: Mobile, id: String, fresh: Boolean, close: (Place?) -> Unit) {
    val page = remember(id) { Document(m, id) }
    val focus = remember { FocusRequester() }
    val scope = rememberCoroutineScope()
    val download = downloads(m)
    var busy by remember { mutableStateOf(false) }
    LaunchedEffect(page) {
        try {
            page.resume()
            if (fresh) focus.requestFocus()
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { page.fault = failure.message ?: "読み込めませんでした" }
    }
    fun save(place: Place?) {
        busy = true
        scope.launch {
            try {
                page.save()
                close(place)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { page.fault = failure.message ?: "保存できませんでした" }
            finally { busy = false }
        }
    }
    Stack(Modifier.fillMaxWidth()) {
        Entry(page.values["title"].orEmpty(), { page.write("title", it) }, Modifier.fillMaxWidth(), tip = "題名", tag = "artifact-title", focus = focus, all = true)
        Wrap(gap = s(1)) {
            for (kind in page.choices("format")) Chip(kind.text("name"), page.values["format"] == kind.text("id"), tag = "format:${kind.text("id")}") {
                page.write("format", kind.text("id"))
            }
        }
    }
    Entry(
        page.values["body"].orEmpty(), { page.write("body", it) }, Modifier.fillMaxWidth().height(u(440)), tip = "本文", tag = "artifact-body", mono = true,
        lines = 2, size = Size.XS,
    )
    if (page.values["format"] == "composed") Wrap(gap = s(1)) {
        for (part in page.parts) Line(Modifier.panel(C.background, C.border, Round.md).padding(start = s(2)), s(1)) {
            Txt(page.choices("parts").firstOrNull { it.text("id") == part }?.text("name") ?: part, size = Size.XS, lines = 1)
            RemoveX("部品を外す", "part:$part") { page.write("parts", (page.parts - part).joinToString(",")) }
        }
        Btn("部品", "plus", fill = Fill.Ghost, size = Big.S, tag = "add-part", place = { at ->
            m.layers.menu(at, page.choices("parts").filter { it.text("id") !in page.parts }.map { row ->
                Choice(row.text("name")) { page.write("parts", (page.parts + row.text("id")).joinToString(",")) }
            })
        }) {}
    }
    Wrap(Modifier.fillMaxWidth()) {
        Select(
            if (page.values["task"].isNullOrEmpty()) "タスクなし" else page.name("task"), tag = "artifact-task", tip = "関連タスク", icon = "list-todo", small = true,
        ) { at ->
            m.layers.menu(at, page.choices("task").map { row ->
                Choice(row.text("name"), checked = row.text("id") == page.values["task"]) { page.write("task", row.text("id")) }
            })
        }
        for (file in page.form?.rows("files").orEmpty()) Line(gap = s(1)) {
            Icon("file", size = rem(.875f), tint = C.mutedText)
            Quiet(file.text("name"), lines = 1)
        }
    }
    if (page.fault.isNotEmpty()) Txt(page.fault, Modifier.testTag("fault"), color = C.danger)
    Line(Modifier.fillMaxWidth()) {
        Btn(icon = "external-link", fill = Fill.Ghost, tip = "保存して開く", tag = "open-artifact", enabled = !busy) { save(Place("artifact", id)) }
        Btn(icon = "file-down", fill = Fill.Ghost, tip = "ダウンロード", tag = "download-artifact") { download(id) }
        Push()
        Btn("キャンセル", fill = Fill.Ghost, tag = "cancel-artifact") {
            page.forget()
            close(null)
        }
        Btn("保存", fill = Fill.Primary, tag = "save-artifact", busy = busy) { save(null) }
    }
}

private const val ORIGIN = "https://artifact.invalid/"
private val POLICY = listOf(
    "default-src 'none'", "img-src 'self' data: blob:", "media-src 'self' data: blob:", "script-src 'self' 'unsafe-inline'", "style-src 'self' 'unsafe-inline'",
    "font-src 'self' data:", "frame-src 'self'", "base-uri 'none'", "form-action 'none'", "worker-src 'none'",
).joinToString("; ")

private class LocalFiles(document: JSONObject) : WebViewClient() {
    private val cache = document.text("cache")
    private val assets = document.rows("assets").associateBy { it.text("name") }

    private fun answer(status: Int, reason: String) = WebResourceResponse("text/plain", "utf-8", status, reason, emptyMap(), byteArrayOf().inputStream())

    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = request.isForMainFrame || !request.url.toString().startsWith(ORIGIN)

    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        val uri = request.url
        if (uri.scheme in setOf("data", "blob", "about")) return null
        val file = (if (uri.toString().startsWith(ORIGIN)) assets[uri.path?.removePrefix("/")] else null) ?: return answer(403, "Blocked")
        val slot = file.text("slot").toUIntOrNull()
        val stream = if (slot == null) Base64.decode(file.text("data"), Base64.DEFAULT).inputStream()
        else runCatching { File(cache, slot.toString()).inputStream() }.getOrNull() ?: return answer(404, "Missing")
        val headers = mapOf("Content-Security-Policy" to POLICY, "Cache-Control" to "no-store")
        return WebResourceResponse(file.text("mime").substringBefore(';'), "utf-8", 200, "OK", headers, stream)
    }
}

@Composable
private fun Paper(document: JSONObject, scripts: Boolean, modifier: Modifier) = key(document, scripts, Look.dark) {
    AndroidView(
        modifier = modifier.clipToBounds().testTag("artifact-view"),
        factory = { context ->
            WebView(context.toned(Look.dark)).apply {
                outlineProvider = ViewOutlineProvider.BOUNDS
                clipToOutline = true
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                settings.blockNetworkLoads = true
                settings.domStorageEnabled = false
                settings.javaScriptEnabled = scripts
                settings.setSupportMultipleWindows(false)
                webViewClient = LocalFiles(document)
                val head = """<meta http-equiv="Content-Security-Policy" content="$POLICY"><meta name="viewport" content="width=device-width,initial-scale=1">"""
                loadDataWithBaseURL(ORIGIN, head + document.text("html"), "text/html", "utf-8", null)
            }
        },
        onRelease = {
            it.stopLoading()
            it.destroy()
        },
    )
}
