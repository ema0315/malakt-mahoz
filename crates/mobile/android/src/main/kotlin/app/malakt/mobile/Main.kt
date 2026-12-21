package app.malakt.mobile

import android.app.Application
import android.app.KeyguardManager
import android.view.WindowManager
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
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
        @JvmStatic external fun stopHttp()
        @JvmStatic external fun call(path: String, input: String): String
    }

    private val client by viewModels<Mobile>()

    private val verify = registerForActivityResult(StartActivityForResult()) { result ->
        client.verified(result.resultCode==RESULT_OK)
    }

    fun authenticate(enable:Boolean?) {
        val manager=getSystemService(KeyguardManager::class.java)
        val request=manager.createConfirmDeviceCredentialIntent("Malakt Mahoz","本人確認を行います")
        if(request==null || !manager.isDeviceSecure) {
            client.error="端末の画面ロックを設定してからお試しください"
            return
        }
        client.authentication=client.profile to enable
        verify.launch(request)
    }

    override fun onKeyDown(keyCode:Int,event:android.view.KeyEvent):Boolean {
        if(!client.locked && client.form==null) {
            if(event.isAltPressed && keyCode in listOf(21,22)) { client.move(keyCode==21);return true }
            if(event.isCtrlPressed && client.shortcut(event.getUnicodeChar(0).toChar().lowercase())) return true
        }
        return super.onKeyDown(keyCode,event)
    }

    override fun onUserInteraction() {
        super.onUserInteraction()
        client.resetTimer()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(statusBarStyle=androidx.activity.SystemBarStyle.dark(android.graphics.Color.TRANSPARENT))
        setContent {
            val protect=client.lockEnabled || client.locked || client.sensitive || client.form?.text("kind")=="chat"
            SideEffect {
                val flag=WindowManager.LayoutParams.FLAG_SECURE
                if(protect) window.addFlags(flag) else window.clearFlags(flag)
            }
            Dashboard(client)
        }
    }

    private var pulse:Job?=null
    override fun onResume() {
        super.onResume()
        BackgroundWork.visible=true
        if(!client.locked && client.form==null && BackgroundWork.allowed(this,client.profile))client.refresh()
        pulse?.cancel()
        pulse=CoroutineScope(Dispatchers.Main).launch {
            while(isActive) {delay(30_000);client.pulse()}
        }
    }
    override fun onPause(){
        pulse?.cancel()
        BackgroundWork.visible=false
        super.onPause()
    }

    override fun onStop() {
        if (!isChangingConfigurations) {
            client.cancel()
            client.background()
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

class Mobile @JvmOverloads constructor(app: Application, private val worker:Boolean=false) : AndroidViewModel(app) {
    private val prefs = app.getSharedPreferences("profiles", 0)
    var lowerEditor by mutableStateOf(prefs.getBoolean("lowerEditor",false))
        private set
    fun changeHeight(useLower:Boolean){
        lowerEditor=useLower
        prefs.edit().putBoolean("lowerEditor",useLower).apply()
    }
    var shortcuts by mutableStateOf(JSONObject(prefs.getString("shortcuts","{}")!!))
    var paneAction by mutableStateOf("")
    fun keyText(name:String)=shortcuts.text(name).ifEmpty {defaultKeys.getValue(name)}
    fun bind(name:String,key:String){
        shortcuts=if(name.isEmpty())JSONObject() else JSONObject(shortcuts.toString()).put(name,key)
        prefs.edit().putString("shortcuts",shortcuts.toString()).apply()
    }
    fun shortcut(key:String):Boolean{
        when(val name=defaultKeys.keys.firstOrNull {keyText(it)==key} ?:return false){
            "新しいウィンドウ" -> selectWindow()
            "前のウィンドウ" -> selectWindow((active+windows.size-1)%windows.size)
            "次のウィンドウ" -> selectWindow((active+1)%windows.size)
            "ウィンドウを複製" -> selectWindow(active,true)
            "ウィンドウを閉じる" -> closeWindow(active)
            "設定" -> edit("settings")
            "戻る" -> move(true)
            "進む" -> move(false)
            "タスク" -> navigate("tasks")
            "bot" -> navigate("bots")
            "同期" -> navigate("sync")
            "その他" -> navigate("more")
            "ターミナル" -> navigate("more",name)
            else -> if(page=="ターミナル") paneAction=name else return false
        }
        return true
    }
    private val files = app.filesDir
    private val cache = app.cacheDir
    private val resolver = app.contentResolver
    companion object { private val gate = Mutex() }
    var profiles by mutableStateOf(JSONObject(prefs.getString("names", "{}")!!).put("data","標準"))
    var profile by mutableStateOf(prefs.getString("current","data")!!)
    var hasAlerts by mutableStateOf(prefs.getBoolean("alerts.$profile",false))
        private set

    suspend fun updateAlarms(enabled:Boolean) {
        val rows=if(enabled) send(native("alerts")).rows("alerts") else emptyList()
        val context=getApplication<Application>()
        val target=profile
        withContext(Dispatchers.IO) { Alerts.apply(context,target,rows) }
    }

    fun schedule(enabled:Boolean)=perform {
        updateAlarms(enabled)
        prefs.edit().putBoolean("alerts.$profile",enabled).apply()
        hasAlerts=enabled
    }

    val connections=Connections(prefs)
    var lockEnabled by mutableStateOf(prefs.getBoolean("lock.$profile",false))
        private set
    var locked by mutableStateOf(lockEnabled)
        private set
    var sensitive by mutableStateOf(false)
    var authentication:Pair<String,Boolean?>?=null
    private var timer:Job?=null
    var message by mutableStateOf("")
    private val draftFolder=app.noBackupFilesDir
    private var draftUnavailable=false
    var drafts by mutableStateOf(emptyList<ResumeDraft>())
        private set
    val windows=mutableStateListOf(WorkWindow())
    var active by mutableIntStateOf(0)
    var sidebar by mutableStateOf(false)
    var tab by mutableStateOf("tasks")
    var page by mutableStateOf("")
    var home by mutableStateOf(JSONObject())
    var form by mutableStateOf<JSONObject?>(null)
        private set
    val editorValues = mutableStateMapOf<String,String>()
    var preview by mutableStateOf<JSONObject?>(null)
        private set
    private var previewFolder:File?=null
    fun closePreview(){
        preview=null
        previewFolder?.deleteRecursively()
        previewFolder=null
    }

    override fun onCleared(){
        closePreview()
        super.onCleared()
    }
    var error by mutableStateOf("")
    var busy by mutableStateOf(false)
    private var runningBot by mutableStateOf("")
    fun isRunning(id:String)=!locked && id.isNotEmpty() && runningBot=="$profile.$id"
    var choosingPane by mutableStateOf(false)
    val modelCache=mutableStateMapOf<String,List<JSONObject>>()
    fun availableModels(config:Connection?=null):List<JSONObject>{
        val rows=home.rows("services")
        val active=config ?: runCatching{connections.read(profile)}.getOrNull()
        val id=active?.selection(rows) ?: "openai"
        modelCache["$profile.$id."+active?.endpoint.orEmpty()]?.let{return it}
        val result=rows.firstOrNull{it.text("id")==id}?.rows("models").orEmpty().toMutableList()
        val model=active?.model.orEmpty()
        if(model.isNotEmpty() && result.none {it.text("id")==model})result.add(JSONObject().put("id",model).put("name",model).put("group","選択中"))
        return result
    }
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

    var wallpaper by mutableStateOf(prefs.getString("wallpaper.$profile","").orEmpty())
    fun setPhoto(path:String){
        prefs.edit().putString("wallpaper.$profile",path).apply()
        wallpaper=path
    }
    init {
        if(!worker) restoreWindows()
        if(!worker && !locked) { loadDrafts(); refresh() }
    }

    fun verified(ok:Boolean) {
        val request=authentication ?: return
        authentication=null
        if(!ok || request.first!=profile) return
        request.second?.let {
            if(!prefs.edit().putBoolean("lock.$profile",it).commit()) {
                error="ロックの変更を保存できませんでした"
                return
            }
            lockEnabled=it
            BackgroundWork.schedule(getApplication<Application>())
        }
        locked=false
        if(drafts.isEmpty()) loadDrafts()
        resetTimer()
        refresh()
    }

    fun background() {
        if(prefs.getBoolean("resume.$profile",false)){
            val original=form?.optJSONObject("values")
            if(original!=null && editorValues.any{(k,v)->original.text(k)!=v})keepDraft(close=false)
        }
        saveWindows()
        Main.stopHttp()
        if(form?.text("kind")=="chat") editorValues["token"]=""
        if(lockEnabled) {
            timer?.cancel()
            sidebar=false
            locked=true
            cancel()
        }
    }

    fun resetTimer() {
        timer?.cancel()
        val minutes=home.text("autoLock").toLongOrNull() ?: return
        if(lockEnabled && !locked && minutes>0) timer=viewModelScope.launch {
            delay(minutes*60000L)
            background()
        }
    }

    private fun loadDrafts() {
        drafts=emptyList()
        if(locked) return
        try {
            drafts=ResumeDraft.read(draftFolder,profile)
            draftUnavailable=false
        } catch(_:Exception) {
            draftUnavailable=true
            message="下書きを開けませんでした。端末のロックを解除してからもう一度お試しください。"
        }
    }

    fun keepDraft(close:Boolean=true) {
        val current=form ?: return
        if(locked || busy || current.text("kind")=="stats") return
        val values=if(current.text("kind")=="chat"){
            if(current.text("routine").isNotEmpty() || editorValues["message"].isNullOrEmpty())return
            mapOf("message" to editorValues["message"].orEmpty())
        }else editorValues.filterKeys {it!="token"}
        val next=listOf(ResumeDraft(current,values))+drafts.filter {it.source!==current}
        try {
            check(!draftUnavailable)
            ResumeDraft.write(draftFolder,profile,next)
            drafts=next
            if(close)closeEditor()
        } catch(_:Exception) { error="下書きを残せませんでした。入力内容はこの画面に残っています。" }
    }

    fun removeDraft(source:JSONObject,afterSave:Boolean=false) {
        if(drafts.none { it.source===source }) return
        val next=drafts.filter { it.source!==source }
        try {
            ResumeDraft.write(draftFolder,profile,next)
            drafts=next
            if(!afterSave) closeEditor()
        } catch(_:Exception) {
            message=(if(afterSave) "保存しましたが、" else "")+"下書きを削除できませんでした。"
        }
    }

    fun resumeDraft(draft:ResumeDraft) {
        if(locked || busy || form!=null || draft !in drafts) return
        sidebar=false
        if(draft.source.text("kind")=="chat"){
            val activeProfile=profile
            perform {
                val saved=draft.source
                val next=send(native("conversation").put("bot",saved.text("bot")).put("id",saved.text("id")).put("workspace",saved.text("workspace")),activeProfile)
                if(locked || profile!=activeProfile || form!=null)return@perform
                drafts=drafts.map{if(it===draft)ResumeDraft(next,draft.values)else it}
                openEditor(next)
                editorValues["message"]=draft.values["message"].orEmpty()
            }
        }else{
            openEditor(draft.source)
            editorValues.putAll(draft.values)
        }
    }

    suspend fun send(request: JSONObject, target: String = profile): JSONObject {
        val path = File(files, "$target.sqlite3").absolutePath
        return gate.withLock {
            val actor=when(request.text("action")){
                "ask" -> request.optJSONObject("original")?.text("bot").orEmpty()
                "arrange" -> home.text("mainBotId")
                else -> ""
            }
            if(actor.isNotEmpty())runningBot="$target.$actor"
            try { withContext(Dispatchers.IO) {
                val values=request.optJSONObject("values")
                val outgoing=if(request.text("action") in setOf("ask","arrange","job","models") && values?.text("provider")=="chatgpt" && values.text("endpoint")==planEndpoint && values.text("token").isEmpty()) {
                    check(!locked && profile==target)
                    val saved=connections.read("plan.$target") ?: error("設定 → AI で ChatGPT を選び、サインインしてください")
                    val renewal=JSONObject(Main.call(path,native("account").put("command","token").put("secret",saved.token).toString()))
                    if(renewal.has("error"))error(renewal.text("error"))
                    connections.savePlan(target,renewal)
                    check(!locked && profile==target)
                    JSONObject(request.toString()).apply {getJSONObject("values").put("token",renewal.text("token"))}
                }else request
                val out = JSONObject(Main.call(path, outgoing.toString()))
                if (out.has("error")) throw IllegalStateException(out.text("error"))
                out
            } } finally {if(actor.isNotEmpty())runningBot=""}
        }
    }

    private fun perform(block: suspend () -> Unit) {
        if (busy || locked) return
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

    suspend fun pulse(manual:Boolean=false):Boolean{
        val target=profile
        if(!BackgroundWork.begin(target))return false
        return try {runJobs(manual)} finally {BackgroundWork.finish(target)}
    }

    private suspend fun runJobs(manual:Boolean):Boolean{
        var success=true
        val target=profile
        val jobs=home.optJSONObject("jobs") ?: return false
        for((command,minutes) in listOf("tick" to 1,"daily" to 1,"routine" to 1,"watch" to jobs.optInt("interval",15),"release" to 1440)){
            if(!currentCoroutineContext().isActive || locked || busy || form!=null || target!=profile || phase.isNotEmpty()) return false
            if(worker && !BackgroundWork.allowed(getApplication<Application>(),target))return false
            if(command=="routine" && !jobs.optBoolean("auto")) continue
            if(command=="watch" && !jobs.optBoolean("watch")) continue
            if(command=="release" && !jobs.optBoolean("refresh")) continue
            val key="last.$target.$command"
            val now=System.currentTimeMillis()
            if(!(manual && command=="tick") && now-prefs.getLong(key,0)<minutes*60_000L) continue
            prefs.edit().putLong(key,now).apply()
            val ok=backgroundJob(command,target)
            currentCoroutineContext().ensureActive()
            if(locked || target!=profile || (worker && !BackgroundWork.allowed(getApplication<Application>(),target)))return false
            BackgroundWork.record(getApplication<Application>(),target,command,ok)
            if(!ok){
                prefs.edit().putLong(key,now-minutes*60_000L+60_000L).apply()
                success=false
            }
        }
        return success
    }

    private suspend fun backgroundJob(command:String,target:String,id:String=""):Boolean {
        if(locked || target!=profile) return false
        try {
            val values=if(command in setOf("watch","routine","icon","daily")) connections.read(target)?.json() ?: JSONObject() else JSONObject()
            values.put("id",id)
            if(command=="icon" && !values.has("endpoint")) return false
            if(command=="watch") values.put("github",connections.read("github.$target")?.token ?: error("設定 → AI → GitHub で接続してください"))
            val result=send(native("job").put("command",command).put("values",values),target)
            if(locked || profile!=target) return false
            if(result.text("message").isNotBlank() && (command!="release" || result.optBoolean("changed")))message=result.text("message")
            if(!worker && result.optBoolean("changed")) refresh()
            return true
        } catch(e:CancellationException){throw e}
        catch(e:Exception){if(!locked && profile==target) message=e.message.orEmpty();return false}
    }

    private suspend fun load() {
        val timeout=home.text("autoLock")
        home = send(native("home").put("query",query).put("filter",filter).put("order",order).put("workspace",workspace))
        if(timeout!=home.text("autoLock")) resetTimer()
        if(hasAlerts) {
            try { updateAlarms(true) }
            catch (_:Exception) {message="期限通知を更新できませんでした"}
        }
    }

    fun refresh() {
        saveWindows()
        if (busy) refreshPending = true
        else perform { load() }
    }
    private fun snapshot()=windows[active].copy(current=Location(tab,page),workspace=workspace,query=query,filter=filter,order=order)

    private fun show(state:WorkWindow) {
        if(tab=="sync") cancel()
        windows[active]=state
        applyWindow(state)
        refresh()
    }

    private fun applyWindow(state:WorkWindow) {
        tab=state.current.tab
        page=state.current.page
        workspace=state.workspace
        filter=state.filter
        query=state.query
        order=state.order
    }

    fun saveWindows(){
        if(worker || !prefs.getBoolean("resume.$profile",false))return
        val list=windows.mapIndexed {i,w -> (if(i==active)snapshot() else w).toRecord()}
        val record=JSONObject().put("active",active).put("windows",org.json.JSONArray(list))
        prefs.edit().putString("windows.$profile",record.toString()).apply()
    }

    fun restoreWindows(){
        if(!prefs.getBoolean("resume.$profile",false))return
        val session=runCatching {
            val data=JSONObject(prefs.getString("windows.$profile","{}")!!)
            val restored=data.rows("windows").map {it.toWorkWindow()}
            val index=data.getInt("active")
            require(index in restored.indices)
            index to restored
        }.getOrNull()
        if(session!=null) {
            windows.clear()
            windows.addAll(session.second)
            active=session.first
        }else {
            windows[0]=WorkWindow(current=Location(prefs.getString("lastTab.$profile","tasks")!!,prefs.getString("lastPage.$profile","")!!))
        }
        applyWindow(windows[active])
    }

    fun reorderWindow(from:Int,to:Int){
        if(busy || locked || from !in windows.indices || to !in windows.indices)return
        val selected=windows[active]
        windows.add(to,windows.removeAt(from))
        active=windows.indexOfFirst {it===selected}
        saveWindows()
    }

    fun navigate(next:String, detail:String="") {
        if(busy || locked || form!=null) return
        val old=snapshot()
        val target=Location(next,detail)
        if(target!=old.current) show(old.copy(current=target,back=old.back+old.current,ahead=emptyList()))
    }

    fun move(back:Boolean) {
        if(locked || busy || form!=null) return
        val old=snapshot()
        if(back && old.back.isNotEmpty()) show(old.copy(current=old.back.last(),back=old.back.dropLast(1),ahead=old.ahead+old.current))
        if(!back && old.ahead.isNotEmpty()) show(old.copy(current=old.ahead.last(),back=old.back+old.current,ahead=old.ahead.dropLast(1)))
    }

    fun selectWindow(index:Int=windows.size,duplicate:Boolean=false,pane:JSONObject?=null) {
        if(busy || locked || form!=null || index !in 0..windows.size || (duplicate && index==windows.size)) return
        windows[active]=snapshot()
        if(duplicate){
            val item=windows[index]
            windows.add(item.copy(terminal=TerminalSession(),name=item.name.ifEmpty {item.current.page.ifEmpty {titles[item.current.tab].orEmpty()}}+" のコピー"))
        }else if(pane!=null) {
            windows.add(WorkWindow(name=pane.text("name"),workspace=pane.text("workspace"),
                bot=pane.text("bot"),chat=pane.text("chat"),current=Location(pane.text("tab").ifBlank{"more"},pane.text("page"))))
        }else if(index==windows.size) windows.add(WorkWindow())
        active=if(duplicate)windows.lastIndex else index
        sidebar=false
        val selected=windows[active]
        if(selected.bot.isNotEmpty() && selected.current.tab=="bots"){
            applyWindow(selected)
            conversation(selected.bot,selected.chat.ifEmpty { null })
        } else show(selected)
        saveWindows()
    }

    fun closeWindow(index:Int) {
        if(busy || locked || form!=null || index !in windows.indices || windows.size<2) return
        if(index==active) selectWindow(if(index==0) 1 else index-1)
        windows.removeAt(index)
        if(index<active) active--
        saveWindows()
    }

    fun closeEditor() {
        form=null
        closePreview()
        editorValues.clear()
    }

    private fun openEditor(source: JSONObject) {
        val fields=source.getJSONObject("values")
        editorValues.clear()
        fields.keys().forEach { editorValues[it]=fields.text(it) }
        if(source.text("kind")=="chat") connections.read(profile)?.let {
            editorValues["endpoint"]=it.endpoint
            editorValues["provider"]=it.selection(home.rows("services"))
            editorValues["model"]=source.text("botModel").ifBlank {it.model}
        }
        form=source
    }

    fun edit(kind: String, id: String? = null, draft: String? = null, lockSettings:Boolean=false,aiSettings:Boolean=false,service:String="") = perform {
        val request = native("edit").put("kind",kind).put("id",id)
        if (workspace.isNotEmpty()) request.put("workspace",if (workspace=="unfiled") "" else workspace)
        val result = send(request)
        if (draft != null) result.getJSONObject("values").put("body",draft)
        if(service.isNotEmpty())result.put("chooseService",service)
        if(aiSettings && kind=="settings")result.put("openAi",true)
        if(lockSettings && kind=="settings") result.put("openLock",true)
        openEditor(result)
    }

    fun deleteItem(source:JSONObject)=perform {
        val kind=source.text("kind")
        send(native("delete").put("kind",kind).put("id",source.text("id")).put("original",source.getJSONObject("values")))
        if(kind=="workspace"){
            workspace=""
            windows.indices.forEach { windows[it]=windows[it].copy(workspace="") }
        }
        removeDraft(source,true)
        closeEditor()
        load()
    }

    fun notificationDraft(id:String)=perform {
        val result=send(native("incoming").put("command","draft").put("values",JSONObject().put("id",id)))
        val draft=send(native("conversation").put("bot",result.text("bot")))
        draft.getJSONObject("values").put("message",result.text("message"))
        openEditor(draft)
    }

    fun conversation(bot: String, id: String? = null, routine: String? = null) = perform {
        val next=send(native("conversation").put("bot",bot).put("id",id).put("routine",routine).put("workspace",workspace))
        if(windows[active].bot.isNotEmpty() && tab=="bots"){
            windows[active]=windows[active].copy(bot=bot,chat=next.text("id"))
            saveWindows()
        }
        openEditor(next)
    }

    fun deleteChat(item:JSONObject)=perform {
        send(native("delete_chat").put("id",item.text("id")).put("bot",item.text("bot")).put("updated",item.getLong("updated")))
        if(form?.text("kind")=="chat" && form?.text("id")==item.text("id"))closeEditor()
        load()
    }

    fun review(source:JSONObject,approve:Boolean) = perform {
        val target=profile
        if(form!==source || locked)return@perform
        val request=source.getJSONObject("pending")
        val reply=send(native("review_proposal").put("id",source.text("id")).put("bot",source.text("bot"))
            .put("expected",request).put("approve",approve),target)
        if(profile!=target || locked)return@perform
        if(form===source) {
            val updated=JSONObject(source.toString())
            updated.remove("pending")
            form=updated.put("history",reply.getJSONArray("history")).put("result",reply.text("output"))
        }
        load()
        for(job in reply.rows("jobs")){
            if(locked || profile!=target)break
            val comment=job.optBoolean("comment")
            if(home.optBoolean(if(comment)"track" else "arrange"))organize(job.text("id"),comment,target).join()
        }
    }

    fun save(source: JSONObject, fields: Map<String,String>, then:(()->Unit)?=null) = perform {
        if (source.text("kind")=="chat") {
            val payload=JSONObject(fields)
            val saved=connections.read(profile)
            val services=home.rows("services")
            val id=payload.text("provider")
            val config=if(id.isNotEmpty() && services.any {it.text("id")==id} && saved?.selection(services)!=id)
                connections.read("option.$id.$profile")?.takeIf{it.selection(services)==id} else saved
            config?.let {
                if(payload.text("endpoint")==it.endpoint) {
                    payload.put("provider",if(it.plan)"chatgpt" else it.provider)
                    if(it.plan)payload.put("token","")
                    else if(payload.text("token").isEmpty())payload.put("token",it.token)
                    it.cwd?.let {path->payload.put("cwd",path)}
                    if(it.endpoint.startsWith(localAgent))payload.put("profileModel",it.model)
                }
            }
            val reply=send(native("ask").put("original",source).put("values",payload))
            removeDraft(source,true)
            if (form===source) {
                editorValues["message"]=""
                editorValues["policy"]="false"
                editorValues["style"]="false"
                editorValues["tools"]="false"
                editorValues["propose"]="false"
                editorValues["expanded_read"]="false"
                editorValues["expanded_write"]="false"
                form=reply
            }
            load()
            return@perform
        }
        val kind = source.text("kind")
        val result = send(native("save").put("kind",kind).put("id",source.opt("id"))
            .put("original",source.getJSONObject("values")).put("values",JSONObject(fields)))
        if (kind=="workspace" && tab=="tasks") workspace = result.text("id")
        removeDraft(source,true)
        closeEditor()
        load()
        if(then!=null) viewModelScope.launch { yield(); if(!locked) then() }
        if(kind=="workspace" && source.text("id").isEmpty() && home.optJSONObject("jobs")?.optBoolean("icon")==true){
            val selected=profile
            viewModelScope.launch {backgroundJob("icon",selected,result.text("id"))}
        }
        if(kind=="task") {
            val comment=source.text("id").isNotEmpty()
            if(home.optBoolean(if(comment) "track" else "arrange") && (!comment || !fields["comment"].isNullOrBlank()))
                organize(result.text("id"),comment,profile)
        }
    }

    fun organize(id:String,comment:Boolean,target:String)=viewModelScope.launch {
        message="保存済み · "+home.text("mainBot")+" が処理中"
        try {
            val connection=connections.read(target) ?: error("設定 → AI で接続先を登録してください")
            val result=send(native("arrange").put("id",id).put("comment",comment).put("values",connection.json()),target)
            if(target==profile) {
                message=result.text("bot")+if(result.optBoolean("changed")) " がタスクを更新しました" else " が確認しました。変更はありません"
                refresh()
            }
        } catch(e:Exception) {
            if(target==profile) message="タスクは保存済みです。"+e.message.orEmpty()
        }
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
        saveWindows()
        val newNames = JSONObject(profiles.toString()).put(key,name)
        val snapshot = send(native("home"),key)
        prefs.edit().putString("names",newNames.toString()).putString("current",key).apply()
        BackgroundWork.stop(getApplication<Application>())
        BackgroundWork.schedule(getApplication<Application>())
        profiles = newNames
        if(tab=="sync") cancel()
        lockEnabled=prefs.getBoolean("lock.$key",false)
        locked=lockEnabled
        Main.stopHttp()
        profile = key
        wallpaper=prefs.getString("wallpaper.$key","").orEmpty()
        hasAlerts=prefs.getBoolean("alerts.$key",false)
        message=""
        loadDrafts()
        active=0
        windows.clear()
        windows.add(WorkWindow())
        home = snapshot
        resetTimer()
        workspace = ""
        query = ""
        order = ""
        filter = ""
        clock = JSONObject()
        endpoint = ""
        page = ""
        tab = "tasks"
        restoreWindows()
        if(!locked)refresh()
    }

    fun chooseProfile(key: String?, name: String) = perform {
        selectProfile(key ?: UUID.randomUUID().toString(),name.trim())
    }

    fun showPreview(source: JSONObject, fields: Map<String,String>) = perform {
        val target=profile
        val folder=File(cache,"artifact-"+java.util.UUID.randomUUID())
        try{
            val result=send(native("preview").put("id",source.opt("id")).put("values",JSONObject(fields)).put("cache",folder.path),target)
            if(!locked && profile==target && form===source){
                closePreview()
                previewFolder=folder
                preview=result.put("cache",folder.path)
            }
        }finally{if(previewFolder!=folder)folder.deleteRecursively()}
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

    fun importFile(uri: Uri, task: String?, artifact: JSONObject? = null,schedule:Boolean=false) = perform {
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
                val result = send(native("attach").put("id",task).put("path",file.absolutePath).put("schedule",schedule))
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

    fun detach(source:JSONObject,file:JSONObject)=perform {
        if(form!==source)return@perform
        val id=file.text("id")
        send(native("detach").put("id",id).put("parent",source.text("id")).put("schedule",source.text("kind")=="schedule"))
        if(form===source){
            val files=org.json.JSONArray()
            source.rows("files").filterNot{it.text("id")==id}.forEach {files.put(it)}
            form=JSONObject(source.toString()).put("files",files)
        }
    }

    fun exportFile(uri: Uri, attachment: String?, artifact: JSONObject? = null,schedule:Boolean=false) = perform {
        val temp = File(cache,UUID.randomUUID().toString())
        try {
            val request = when {
                artifact!=null -> document("bundle",artifact)
                attachment!=null -> native("copy_file").put("id",attachment).put("schedule",schedule)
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
            tab = if (scope=="bots" || scope=="bot_details") "bots" else "tasks"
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
