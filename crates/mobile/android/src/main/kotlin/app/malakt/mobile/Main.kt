package app.malakt.mobile

import android.app.Application
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.*
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import java.io.File
import java.util.UUID
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject

class Main : ComponentActivity() {
    companion object {
        init { System.loadLibrary("malakt_mobile") }
        @JvmStatic external fun call(path: String, input: String): String
    }

    private val client by viewModels<Mobile>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(statusBarStyle=androidx.activity.SystemBarStyle.dark(android.graphics.Color.TRANSPARENT))
        setContent { Dashboard(client) }
    }

    override fun onStop() {
        if (!isChangingConfigurations) {
            client.cancel()
            if (client.form?.text("kind")=="chat") client.closeEditor()
        }
        super.onStop()
    }
}

fun JSONObject.text(key: String) = if (isNull(key)) "" else getString(key)
fun JSONObject.rows(key: String) = optJSONArray(key)?.let { a ->
    List(a.length()) { a.getJSONObject(it) }
}.orEmpty()
fun JSONObject.strings(key: String) = optJSONArray(key)?.let { a ->
    List(a.length()) { a.getString(it) }
}.orEmpty()
fun native(action: String) = JSONObject().put("op","native").put("action",action)
fun pair(op: String) = JSONObject().put("op",op)

class Mobile(app: Application) : AndroidViewModel(app) {
    private val prefs = app.getSharedPreferences("profiles", 0)
    private val files = app.filesDir
    private val cache = app.cacheDir
    private val resolver = app.contentResolver
    private val gate = Mutex()
    var profiles by mutableStateOf(JSONObject(prefs.getString("names", "{}")!!).put("data","標準"))
    var profile by mutableStateOf(prefs.getString("current","data")!!)
    var tab by mutableStateOf("tasks")
    var page by mutableStateOf("")
    var home by mutableStateOf(JSONObject())
    var form by mutableStateOf<JSONObject?>(null)
        private set
    val editorValues = mutableStateMapOf<String,String>()
    var preview by mutableStateOf<JSONObject?>(null)
    var error by mutableStateOf("")
    var busy by mutableStateOf(false)
    var workspace by mutableStateOf("")
    var filter by mutableStateOf("")
    var order by mutableStateOf("")
    var query by mutableStateOf("")
    var scope by mutableStateOf("tasks")
    var endpoint by mutableStateOf("")
    var addresses by mutableStateOf(emptyList<String>())
    var phase by mutableStateOf("")
    var code by mutableStateOf("")
    var address by mutableStateOf("")
    var changes by mutableStateOf(emptyList<JSONObject>())
    val choices = mutableStateMapOf<Int, Boolean>()
    var clock by mutableStateOf(JSONObject())
    private var refreshPending = false
    private var session = 0
    private var poller: Job? = null

    init { refresh() }

    private suspend fun send(request: JSONObject, target: String = profile): JSONObject {
        val path = File(files, "$target.sqlite3").absolutePath
        return gate.withLock {
            withContext(Dispatchers.IO) {
                val out = JSONObject(Main.call(path, request.toString()))
                if (out.has("error")) throw IllegalStateException(out.text("error"))
                out
            }
        }
    }

    private fun perform(block: suspend () -> Unit) {
        if (busy) return
        busy = true
        error = ""
        viewModelScope.launch {
            try { block() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                if (phase.isNotEmpty()) cancel()
                error = failure.message ?: "操作できませんでした"
            } finally {
                busy = false
                if (refreshPending) {
                    refreshPending = false
                    if (error.isEmpty()) refresh()
                }
            }
        }
    }

    private suspend fun load() {
        home = send(native("home").put("query",query).put("filter",filter).put("order",order).put("workspace",workspace))
    }

    fun refresh() {
        if (busy) refreshPending = true
        else perform { load() }
    }
    fun navigate(next: String) {
        if (busy || form != null || next == tab) return
        if (tab == "sync") cancel()
        tab = next
        page = ""
        refresh()
    }

    fun closeEditor() {
        form=null
        preview=null
        editorValues.clear()
    }

    private fun openEditor(source: JSONObject) {
        val fields=source.getJSONObject("values")
        editorValues.clear()
        fields.keys().forEach { editorValues[it]=fields.text(it) }
        form=source
    }

    fun edit(kind: String, id: String? = null, draft: String? = null) = perform {
        val request = native("edit").put("kind",kind).put("id",id)
        if (workspace.isNotEmpty()) request.put("workspace",if (workspace=="unfiled") "" else workspace)
        val result = send(request)
        if (draft != null) result.getJSONObject("values").put("body",draft)
        openEditor(result)
    }

    fun conversation(bot: String, id: String? = null, routine: String? = null) = perform {
        openEditor(send(native("conversation").put("bot",bot).put("id",id).put("routine",routine).put("workspace",workspace)))
    }

    fun save(source: JSONObject, fields: Map<String,String>) = perform {
        if (source.text("kind")=="chat") {
            val reply=send(native("ask").put("original",source).put("values",JSONObject(fields)))
            if (form===source) {
                editorValues["message"]=""
                editorValues["policy"]="false"
                form=reply
            }
            load()
            return@perform
        }
        val kind = source.text("kind")
        val result = send(native("save").put("kind",kind).put("id",source.opt("id"))
            .put("original",source.getJSONObject("values")).put("values",JSONObject(fields)))
        if (kind=="workspace" && tab=="tasks") workspace = result.text("id")
        closeEditor()
        load()
    }

    fun toggle(row: JSONObject) = perform {
        send(native("toggle").put("id",row.text("id")).put("status",row.text("status")))
        load()
    }

    fun markRead() = perform { send(native("read_notices")); load() }

    fun tick(command: String? = null, task: String? = null, length: Int? = null) = perform {
        clock = send(native("clock").put("command",command).put("task",task).put("length",length))
    }

    private suspend fun selectProfile(key: String, name: String) {
        val newNames = JSONObject(profiles.toString()).put(key,name)
        val snapshot = send(native("home"),key)
        prefs.edit().putString("names",newNames.toString()).putString("current",key).apply()
        profiles = newNames
        profile = key
        home = snapshot
        workspace = ""
        query = ""
        order = ""
        filter = ""
        clock = JSONObject()
        endpoint = ""
        page = ""
        tab = "tasks"
    }

    fun chooseProfile(key: String?, name: String) = perform {
        selectProfile(key ?: UUID.randomUUID().toString(),name.trim())
    }

    fun showPreview(source: JSONObject, fields: Map<String,String>) = perform {
        preview=send(native("preview").put("id",source.opt("id")).put("values",JSONObject(fields)))
    }

    private fun document(action: String, source: JSONObject) = native(action)
        .put("id",source.text("id")).put("stamp",source.getJSONObject("values").text("stamp"))

    private suspend fun reloadDocument(source: JSONObject) {
        openEditor(send(native("edit").put("kind","artifact").put("id",source.text("id"))))
        load()
    }

    fun restore(source: JSONObject, version: String) = perform {
        send(document("restore",source).put("n",version.toLong()))
        reloadDocument(source)
    }

    fun importFile(uri: Uri, task: String?, artifact: JSONObject? = null) = perform {
        val staging = File(cache,UUID.randomUUID().toString()).apply { mkdir() }
        try {
            val file = withContext(Dispatchers.IO) {
                val raw = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME),null,null,null)?.use {
                    if (it.moveToFirst()) it.getString(0) else null
                }
                val name = raw?.substringAfterLast('/')?.takeUnless { it.isBlank() || it=="." || it==".." } ?: "file"
                File(staging,name).also { dest ->
                    checkNotNull(resolver.openInputStream(uri)).use { src -> dest.outputStream().use { src.copyTo(it) } }
                }
            }
            if (artifact != null) {
                send(document("add_asset",artifact).put("path",file.absolutePath))
                reloadDocument(artifact)
            } else if (task != null) {
                val result = send(native("attach").put("id",task).put("path",file.absolutePath))
                val current = form
                if (current != null && current.text("id")==task) {
                    val list = current.getJSONArray("files")
                    list.put(result)
                    form = JSONObject(current.toString())
                }
            } else {
                val key = UUID.randomUUID().toString()
                send(native("import").put("path",file.absolutePath),key)
                selectProfile(key,file.nameWithoutExtension)
            }
        } finally { staging.deleteRecursively() }
    }

    fun exportFile(uri: Uri, attachment: String?, artifact: JSONObject? = null) = perform {
        val temp = File(cache,UUID.randomUUID().toString())
        try {
            val request = when {
                artifact!=null -> document("bundle",artifact)
                attachment!=null -> native("copy_file").put("id",attachment)
                else -> native("export")
            }
            send(request.put("path",temp.absolutePath))
            withContext(Dispatchers.IO) {
                temp.inputStream().use { src -> checkNotNull(resolver.openOutputStream(uri,"wt")).use { src.copyTo(it) } }
            }
        } finally { temp.delete() }
    }

    fun listen() = perform {
        val generation = session
        val found = send(pair("addresses")).strings("addresses")
        if (generation != session) return@perform
        check(found.isNotEmpty()) { "Wi-Fi または有線 LAN に接続してください" }
        if (found.size == 1) connect(found.first()+":0",true) else addresses = found
    }

    fun start(host: String, listen: Boolean) = perform { connect(host,listen) }

    private suspend fun connect(host: String, listen: Boolean) {
        val generation = ++session
        addresses = emptyList()
        phase = if (listen) "接続を待っています" else "接続しています"
        val info = send(pair("start").put("selection",scope).put("address",host).put("listen",listen))
        if (generation != session) return
        address = info.text("address")
        poller = viewModelScope.launch {
            try {
                while (generation == session) {
                    delay(300)
                    val event = send(pair("poll"))
                    if (generation != session) break
                    if (event.has("code")) {
                        code = event.text("code")
                        phase = "照合コードの確認"
                    }
                    if (event.has("changes")) {
                        changes = event.rows("changes")
                        phase = "受信内容の確認"
                        break
                    }
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                if (session == generation) {
                    this@Mobile.cancel()
                    error = failure.message ?: "接続が終了しました"
                }
            }
        }
    }

    fun approve() = perform {
        val generation = session
        send(pair("approve").put("code",code))
        if (generation==session && phase=="照合コードの確認") phase="相手の承認・受信待ち"
    }

    fun applyChanges() = perform {
        val generation = session
        val picks = changes.indices.filter { changes[it].optBoolean("conflict") }.map { choices.getValue(it) }
        send(pair("apply").put("choices",org.json.JSONArray(picks)))
        if (generation==session) {
            cancel()
            tab = if (scope=="bots") "bots" else "tasks"
            load()
        }
    }

    fun cancel() {
        session++
        poller?.cancel()
        addresses = emptyList()
        code = ""
        phase = ""
        address = ""
        changes = emptyList()
        choices.clear()
        if (tab=="sync") viewModelScope.launch { runCatching { send(pair("cancel")) } }
    }
}
