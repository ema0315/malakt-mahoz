package app.malakt.mobile

import android.annotation.SuppressLint
import android.content.Context
import android.content.MutableContextWrapper
import android.view.ViewOutlineProvider
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.net.toUri
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import java.io.File
import java.util.UUID
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.json.JSONObject

private fun version(id: String?): Any? = id?.ifEmpty { null }?.let { it.toLongOrNull() ?: it }

@Composable
private fun downloads(m: Mobile): (String) -> Unit {
    var wanted by remember { mutableStateOf<JSONObject?>(null) }
    var saving by remember { mutableStateOf(false) }
    val pick = rememberLauncherForActivityResult(CreateDocument("application/zip")) { uri ->
        val values = wanted
        if (uri != null && values != null) m.export(uri, native("bundle", "id" to values.text("id"), "stamp" to values.text("stamp")))
        wanted = null
        saving = false
    }
    return save@{ id ->
        if (saving) return@save
        saving = true
        m.run {
            var picking = false
            try {
                val values = m.send(native("edit", "kind" to "artifact", "id" to id)).obj("values").with("id" to id)
                wanted = values
                pick.launch(values.text("title") + ".zip")
                picking = true
            } finally {
                saving = picking
            }
        }
    }
}

@Composable
private fun snapshots(m: Mobile): (Document) -> Unit {
    var wanted by remember { mutableStateOf<JSONObject?>(null) }
    var saving by remember { mutableStateOf(false) }
    val pick = rememberLauncherForActivityResult(CreateDocument("text/html")) { uri ->
        val ask = wanted
        if (uri != null && ask != null) m.export(uri, ask)
        wanted = null
        saving = false
    }
    return save@{ page ->
        if (saving) return@save
        saving = true
        val title = page.values["title"].orEmpty()
        m.run {
            var picking = false
            try {
                val script = m.send(json("snapshot" to "script"))
                val web = page.web ?: return@run
                web.evaluateJavascript(script.text("start"), null)
                repeat(100) {
                    delay(300)
                    val answer = suspendCoroutine<String> { next -> web.evaluateJavascript(script.text("poll")) { next.resume(it) } }
                    if (m.send(json("snapshot" to "look", "answer" to answer, "title" to title)).getBoolean("ready")) {
                        wanted = json("snapshot" to "write", "answer" to answer, "title" to title)
                        pick.launch("$title.html")
                        picking = true
                        return@run
                    }
                }
                error(tr("ページの読み取りが終わりませんでした"))
            } finally {
                saving = picking
            }
        }
    }
}

private fun Mobile.deleteArtifact(id: String, title: String, then: () -> Unit = {}) =
    layers.confirm(tr("アーティファクトを削除"), tr("「{title}」を削除します。元に戻せません。", "title" to title), tr("削除する")) { act("delete_artifact", "id" to id) { then() } }

fun Mobile.artifacts() = layers.dialog(tr("アーティファクト"), u(560)) { layer -> Shelf(this@artifacts, layer) }

fun Mobile.editArtifact(id: String, fresh: Boolean = false, listed: Boolean = false) {
    val back = { if (listed) artifacts() }
    layers.dialog(tr("アーティファクトを編集"), u(820), leave = { back(); true }) { layer ->
        Editor(this@editArtifact, id, fresh) {
            layers.close(layer)
            it?.let { place -> window.go(place) } ?: back()
        }
    }
}

@Composable
private fun Shelf(m: Mobile, layer: DialogLayer) {
    var find by remember { mutableStateOf("") }
    val list = view(m, screen("artifacts", "q" to find)) ?: return
    val scroll = rememberScrollState()
    val download = downloads(m)
    fun edit(id: String, fresh: Boolean = false) {
        m.layers.close(layer)
        m.editArtifact(id, fresh, true)
    }
    Line(gap = s(2)) {
        Entry(find, { find = it }, Modifier.weight(1f), tr("題名・タスクで絞り込み"), tr("検索"), "artifact-search", "search", clear = true)
        Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = tr("アーティファクトを作る"), tag = "add-artifact", place = { at ->
            m.layers.menu(at, list.rows("kinds").map { kind ->
                Choice(kind.text("name"), kind.text("icon")) { m.act("new_artifact", "task" to null, "kind" to kind.text("id")) { edit(it.text("id"), true) } }
            })
        }) {}
    }
    if (list.text("empty").isNotEmpty() && list.rows("rows").isEmpty()) Quiet(list.text("empty"), size = Size.SM)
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
                Choice(tr("開く"), "external-link", run = open), Choice(tr("編集"), "pencil", run = edit), Choice(tr("ダウンロード", "action"), "file-down") { download(id) },
                Choice(kind = "line") {}, Choice(tr("削除"), "trash", danger = true) { m.deleteArtifact(id, title) },
            ))
        }, run = open).padding(s(2)),
    ) {
        Icon(row.text("icon"), size = rem(.875f), tint = C.mutedText)
        Stack(Modifier.weight(1f), s(.5f)) {
            Txt(title, lines = 1)
            Quiet(row.text("meta"), lines = 1)
        }
        Line(gap = s(.5f)) {
            Btn(icon = "pencil", fill = Fill.Ghost, size = Big.XS, tip = tr("編集"), tag = "edit:$id", run = edit)
            Btn(icon = "file-down", fill = Fill.Ghost, size = Big.XS, tip = tr("ダウンロード", "action"), tag = "download:$id") { download(id) }
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.XS, tip = tr("削除"), tag = "delete:$id") { m.deleteArtifact(id, title) }
        }
    }
}

private class Document(private val m: Mobile, private val id: String) {
    private val key = "artifact:$id"
    var form by mutableStateOf<JSONObject?>(null)
    var values by mutableStateOf(emptyMap<String, String>())
    var shown by mutableStateOf<JSONObject?>(null)
    var fault by mutableStateOf("")
    var turn by mutableIntStateOf(0)
        private set
    var editing by mutableStateOf(false)
    var toggle by mutableIntStateOf(0)
    var direct = false
    var web: WebView? = null
    val traffic = m.traffic(id)
    private var quiet = false
    private val directKey = "direct:$id"
    private var left = false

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
        val next = m.send(native("page_open", "id" to id, "n" to version(values["version"])))
        if (shown?.text("mark") != next.text("mark")) {
            if (!quiet && !(editing && shown?.text("host") == next.text("host"))) turn++
            shown = next
        }
        quiet = false
        fault = ""
    }

    fun moved(edits: Boolean) {
        if (edits) left = false
        else if (editing) {
            left = true
            m.drafts[directKey] = ""
        }
        editing = edits
    }

    suspend fun say(path: String, text: String): String {
        val home = m.profile
        val said = m.send(native("page_say", "host" to shown?.text("host"), "at" to path, "text" to text, "draft" to m.drafts[directKey].takeIf { it.isNotEmpty() }?.let(::JSONObject)), home)
        if (said.has("draft") && !left) m.keepDraft(home, directKey, said.optJSONObject("draft")?.toString().orEmpty())
        if (said.has("copy")) m.copy(said.text("copy"))
        if (said.optBoolean("wrote")) {
            quiet = said.optBoolean("quiet")
            m.run { m.load() }
        }
        return said.text("script")
    }
}

@Composable
fun ArtifactPage(m: Mobile, window: Window, id: String) {
    val page = remember(id, m.profile) { Document(m, id) }
    val download = downloads(m)
    val snapshot = snapshots(m)
    var fault by remember(page) { mutableStateOf("") }
    fun leave() {
        if (!window.move(true)) window.go(Place())
    }
    suspend fun load() {
        try {
            page.read()
            page.draw()
            page.traffic.look()
            window.entitle(Place("artifact", id), page.values["title"].orEmpty())
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            fault = failure.message ?: tr("読み込めませんでした")
        }
    }
    LaunchedEffect(m.stamp, page) { load() }
    LaunchedEffect(fault, window.place) {
        if (fault.isEmpty() || window.place != Place("artifact", id)) return@LaunchedEffect
        m.fail(fault)
        fault = ""
        if (page.form == null) leave()
    }
    fun choose(version: String) {
        page.set("version", version)
        m.run { page.draw() }
    }
    Column(Modifier.fillMaxSize().foot().testTag("artifact-page")) {
        Line(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 6.dp), s(1)) {
            val task = page.values["task"].orEmpty()
            Box(Modifier.weight(1f)) {
                if (task.isNotEmpty()) Cluster {
                    Btn(page.name("task"), "list-todo", fill = Fill.Ghost, size = Big.S, tag = "artifact-task") { m.go(json("go" to "task", "id" to task)) }
                }
            }
            Cluster {
                Btn(icon = "pencil", fill = Fill.Ghost, size = Big.S, tip = tr("編集"), tag = "edit-artifact", on = page.editing, enabled = m.writes) {
                    if (!HEARS) m.editArtifact(id)
                    else if (page.values["version"].orEmpty().isEmpty()) page.toggle++
                    else {
                        page.direct = true
                        choose("")
                    }
                }
                TrafficButton(m, page.traffic)
                Btn(icon = "history", fill = Fill.Ghost, size = Big.S, tip = tr("バージョン履歴"), place = { at ->
                    m.layers.menu(at, page.choices("version").map { row ->
                        Choice(row.text("name").takeIf { row.text("id").isNotEmpty() } ?: tr("今のバージョン"), checked = row.text("id") == page.values["version"]) { choose(row.text("id")) }
                    })
                }) {}
                Btn(icon = "file-down", fill = Fill.Ghost, size = Big.S, tip = tr("ダウンロード", "action")) { download(id) }
                Btn(icon = "code-xml", fill = Fill.Ghost, size = Big.S, tip = tr("HTML で保存"), tag = "snapshot-artifact", enabled = page.shown != null) { snapshot(page) }
                Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = tr("削除")) { m.deleteArtifact(id, page.values["title"].orEmpty()) { leave() } }
            }
        }
        if (page.values["version"].orEmpty().isNotEmpty()) Line(Modifier.fillMaxWidth().bottomLine().padding(s(2), s(1)), s(1)) {
            Quiet(page.name("version"), Modifier.weight(1f), lines = 1)
            Btn(tr("このバージョンに戻す"), "rotate-ccw", fill = Fill.Ghost, size = Big.S, tag = "restore-version") {
                m.run {
                    m.send(native("restore", "id" to id, "n" to version(page.values["version"]), "stamp" to page.values["stamp"]))
                    m.load()
                }
            }
            RemoveX(tr("今のバージョンを表示")) { choose("") }
        }
        page.traffic.waits.firstOrNull()?.let { AskBar(m, page.traffic, it.origin) }
        page.shown?.let { Paper(m, page, it, Modifier.fillMaxWidth().weight(1f)) }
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
        catch (failure: Exception) { page.fault = failure.message ?: tr("読み込めませんでした") }
    }
    fun save(place: Place?) {
        busy = true
        scope.launch {
            try {
                page.save()
                close(place)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { page.fault = failure.message ?: tr("保存できませんでした") }
            finally { busy = false }
        }
    }
    Stack(Modifier.fillMaxWidth()) {
        Entry(page.values["title"].orEmpty(), { page.write("title", it) }, Modifier.fillMaxWidth(), tip = tr("題名"), tag = "artifact-title", focus = focus, all = true)
        Wrap(gap = s(1)) {
            for (kind in page.choices("format")) Chip(kind.text("name"), page.values["format"] == kind.text("id"), tag = "format:${kind.text("id")}") {
                page.write("format", kind.text("id"))
            }
        }
    }
    Entry(
        page.values["body"].orEmpty(), { page.write("body", it) }, Modifier.fillMaxWidth().height(u(440)), tip = tr("本文"), tag = "artifact-body", mono = true,
        lines = 2, size = Size.XS,
    )
    Wrap(Modifier.fillMaxWidth()) {
        for (file in page.form?.rows("files").orEmpty()) Line(gap = s(1)) {
            Icon("file", size = rem(.875f), tint = C.mutedText)
            Quiet(file.text("name"), lines = 1)
        }
    }
    if (page.fault.isNotEmpty()) Txt(page.fault, Modifier.testTag("fault"), color = C.danger)
    Line(Modifier.fillMaxWidth()) {
        Btn(icon = "external-link", fill = Fill.Ghost, tip = tr("保存して開く"), tag = "open-artifact", enabled = !busy) { save(Place("artifact", id)) }
        Btn(icon = "file-down", fill = Fill.Ghost, tip = tr("ダウンロード", "action"), tag = "download-artifact") { download(id) }
        Push()
        Btn(tr("キャンセル"), fill = Fill.Ghost, tag = "cancel-artifact") {
            page.forget()
            close(null)
        }
        Btn(tr("保存"), fill = Fill.Primary, tag = "save-artifact", busy = busy) { save(null) }
    }
}

private val LIBRARIES = setOf("cdnjs.cloudflare.com", "cdn.jsdelivr.net", "unpkg.com")

@SuppressLint("SetJavaScriptEnabled")
private class Leaf(private val m: Mobile, private val page: Document, private val shown: JSONObject, context: Context) : WebViewClient() {
    private val host = "artifact.${shown.text("host")}"
    private val origin = "https://$host"
    private var turn = page.turn
    private var toggled = page.toggle
    val web = WebView(context).apply {
        outlineProvider = ViewOutlineProvider.BOUNDS
        clipToOutline = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.domStorageEnabled = true
        settings.javaScriptEnabled = true
        settings.setSupportMultipleWindows(false)
        webViewClient = this@Leaf
        if (HEARS) {
            WebViewCompat.addDocumentStartJavaScript(this, shown.text("script"), setOf(origin))
            WebViewCompat.addWebMessageListener(this, "ipc", setOf(origin)) { view, message, _, top, _ ->
                val text = message.takeIf { top && it.type == WebMessageCompat.TYPE_STRING }?.data?.removePrefix("data:")
                val path = view.url?.toUri()?.path.orEmpty()
                if (text != null) m.run {
                    if (sends(text)) page.traffic.hear(text) { view.evaluateJavascript(it, null) } else view.evaluateJavascript(page.say(path, text), null)
                }
            }
        }
        page.web = this
        loadUrl(origin + if (page.direct) shown.text("edit") else "/")
        page.direct = false
    }

    fun follow() {
        if (toggled != page.toggle) {
            toggled = page.toggle
            web.evaluateJavascript(shown.text("toggle"), null)
        } else if (turn != page.turn) web.reload()
        turn = page.turn
    }

    override fun doUpdateVisitedHistory(view: WebView, url: String, again: Boolean) {
        page.moved(url.toUri().path == shown.text("edit"))
    }

    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
        if (request.url.host == host) return false
        if (request.isForMainFrame) m.run { m.go(m.send(native("page_link", "url" to request.url.toString()))) }
        return true
    }

    private fun refused() = WebResourceResponse("text/plain", "utf-8", 403, "Blocked", emptyMap(), byteArrayOf().inputStream())

    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        val uri = request.url
        if (uri.scheme in setOf("data", "blob", "about") || uri.scheme == "https" && uri.host in LIBRARIES) return null
        if (uri.host != host) return refused()
        val file = File(m.cache, UUID.randomUUID().toString())
        return try {
            val ask = native("page_body", "host" to shown.text("host"), "at" to uri.encodedPath, "path" to file.absolutePath)
            val said = runBlocking { m.send(ask) }
            val status = said.getInt("status")
            val headers = mapOf("Content-Security-Policy" to said.text("policy"), "Cache-Control" to "no-store")
            WebResourceResponse(said.text("mime"), "utf-8", status, if (status == 200) "OK" else "Missing", headers, file.readBytes().inputStream())
        } catch (failure: Exception) {
            m.run { throw failure }
            refused()
        } finally { file.delete() }
    }
}

@Composable
private fun Paper(m: Mobile, page: Document, shown: JSONObject, modifier: Modifier) = key(shown.text("host")) {
    val toned = LocalContext.current.toned(Look.dark)
    val sheet = remember { Leaf(m, page, shown, MutableContextWrapper(toned)) }
    val (turn, toggle) = page.turn to page.toggle
    AndroidView(
        modifier = modifier.clipToBounds().testTag("artifact-view"),
        factory = { sheet.web },
        update = {
            (it.context as MutableContextWrapper).baseContext = toned
            it.readToneAgain()
        },
        onRelease = {
            it.stopLoading()
            it.destroy()
            if (page.web === it) page.web = null
            page.editing = false
        },
    )
    LaunchedEffect(turn, toggle) { sheet.follow() }
}
