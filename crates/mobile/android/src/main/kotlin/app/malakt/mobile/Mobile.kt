package app.malakt.mobile

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.SystemClock
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.AndroidUiDispatcher
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import java.io.File
import java.util.UUID
import kotlin.concurrent.thread
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject

val defaultKeys = linkedMapOf(
    "新しいタブ" to "n", "前のタブ" to "u", "次のタブ" to "i", "タブを複製" to "y", "タブを閉じる" to "k",
    "設定" to ",", "戻る" to "[", "進む" to "]", "ホーム" to "0", "すべてのタスク" to "1", "bot" to "2", "通知" to "3", "ターミナル" to "t", "元に戻す" to "z",
    "前のターミナル" to "h", "ターミナルを分割" to "g", "ターミナルを追加" to "d", "次のターミナル" to "j", "ターミナルを閉じる" to "w",
)

private val earlierKeys = mapOf(
    "新しいウィンドウ" to "新しいタブ", "前のウィンドウ" to "前のタブ", "次のウィンドウ" to "次のタブ", "ウィンドウを複製" to "タブを複製", "ウィンドウを閉じる" to "タブを閉じる",
    "タスク" to "すべてのタスク", "前のペイン" to "前のターミナル", "次のペイン" to "次のターミナル", "分割を切り替え" to "ターミナルを分割",
    "ペインを追加" to "ターミナルを追加", "ペインを閉じる" to "ターミナルを閉じる",
)

fun boundKeys(saved: JSONObject): JSONObject = JSONObject().also { for (name in saved.keys()) it.put(earlierKeys[name] ?: name, saved.text(name)) }

class Mobile @JvmOverloads constructor(app: Application, private val worker: Boolean = false) : AndroidViewModel(app) {
    companion object { private val renewal = Mutex() }

    val prefs = app.getSharedPreferences("profiles", 0)
    private val files = app.filesDir
    val cache: File = app.cacheDir
    private val resolver = app.contentResolver
    val connections = Connections(prefs)
    val layers by lazy { Layers(CoroutineScope(SupervisorJob() + AndroidUiDispatcher.Main)) }

    var profiles by mutableStateOf(JSONObject(prefs.getString("names", "{}")!!).let { if (it.has("data")) it else it.put("data", "デフォルト") })
        private set
    var profile by mutableStateOf(prefs.getString("current", "data")!!)
        private set
    var hasAlerts by mutableStateOf(prefs.getBoolean("alerts.$profile", false))
        private set
    var lockEnabled by mutableStateOf(prefs.getBoolean("lock.$profile", false))
        private set
    private val shut = mutableStateOf(lockEnabled || mirrors(profile))
    var locked: Boolean
        get() = shut.value
        private set(on) {
            shut.value = on
            Main.holdHttp(on)
        }
    var sensitive by mutableStateOf(false)
    var authentication: Pair<String, Boolean?>? = null
    var proven: (() -> Unit)? = null
    var asks by mutableStateOf(shut.value)
    var opened = false
        private set
    var clock: () -> Long = SystemClock::elapsedRealtime
    private var used = 0L
    private var shown = false
    private var timer: Job? = null

    var stamp by mutableIntStateOf(0)
        private set
    var reading by mutableIntStateOf(0)
        private set
    var checking by mutableStateOf(false)
        private set
    var why = ""
        private set
    var working by mutableIntStateOf(0)
        private set
    var shell by mutableStateOf(JSONObject())
        private set
    var base by mutableStateOf(JSONObject())
        private set
    var far by mutableStateOf(JSONObject())
        private set
    private var following: Job? = null
    val drafts = Drafts(app.noBackupFilesDir)
    val talks = mutableStateMapOf<String, Talk>()
    private val away = HashMap<String, Map<String, Talk>>()
    val arranging = mutableStateMapOf<String, String>()
    val answers = mutableStateListOf<Answer>()
    val sync = Sync(this)
    val remote = Remote(this)
    var awake by mutableStateOf(!worker)
        private set
    private val told = HashMap<String, String>()
    private val linked = mutableMapOf<String, Accounts>()
    val accounts get() = linked.getOrPut(profile) { Accounts(this) }
    val plan = Plan(this)
    val github = Github(this)
    val lists = mutableStateMapOf<String, Listed>()
    val unsaved = mutableStateMapOf<String, Connection>()
    val minds = mutableStateMapOf<String, Mindset>()
    private var asked by mutableStateOf(prefs.getString("service.$profile", "")!!)
    var wanted
        get() = asked
        set(next) {
            asked = next
            prefs.edit().putString("service.$profile", next).apply()
        }

    val windows = mutableStateListOf(Window())
    var active by mutableIntStateOf(0)
        private set
    val window get() = windows[active.coerceIn(windows.indices)]
    var naming by mutableStateOf("")

    var shortcuts by mutableStateOf(boundKeys(JSONObject(prefs.getString("shortcuts", "{}")!!)))
        private set

    val scope get() = viewModelScope
    val path get() = path(profile)
    private fun path(profile: String) = File(files, "$profile.sqlite3").absolutePath

    init {
        if (!worker) {
            Main.holdHttp(locked)
            File(cache, "open").deleteRecursively()
            restoreWindows()
            Look.path = path
            if (locked) scope.launch { runCatching { Look.read(call(screen("look"), profile)) } } else open()
        }
    }

    private fun open() {
        try { drafts.load(profile) } catch (_: Exception) { fail("書きかけの文を開けませんでした") }
        if (mirrored) follow() else refresh()
    }

    private fun follow(fresh: Boolean = true) {
        following?.cancel()
        if (fresh) far = JSONObject()
        if (!mirrored || locked || worker) return
        val target = profile
        following = scope.launch {
            var seen = 0L
            var shown = ""
            while (target == profile && !locked) {
                try {
                    var news = hear(far("wait", "after" to seen))
                    if (news.text("state") == "closed") news = send(far("open", "secret" to pcSecret(), "lock" to true), target)
                    if (target != profile || locked) return@launch
                    seen = news.getLong("revision")
                    if (news.optBoolean("bare") && !pcUnguarded) layers.clear()
                    if (news.toString() != far.toString()) far = news
                    val name = news.text("name")
                    if (name.isNotEmpty() && name != profiles.text(target)) nameProfile(target, name)
                    val next = "${news.optLong("changes")}.${news.optBoolean("open")}"
                    if (next != shown && !pcUnguarded && (news.optBoolean("open") || news.optLong("at") > 0)) {
                        load()
                        shown = next
                    }
                } catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { delay(2000) }
            }
        }
    }

    fun fail(text: String) {
        if (!worker) layers.say(text, true)
    }

    fun say(text: String, undo: (() -> Unit)? = null) {
        if (!worker) layers.say(text, false, undo)
    }

    private fun reply(request: JSONObject, target: String): JSONObject {
        val answer = JSONObject(Main.call(path(target), request.toString()))
        if (answer.has("error")) error(answer.text("error"))
        return answer
    }

    private suspend fun call(request: JSONObject, target: String): JSONObject = withContext(Dispatchers.IO) { reply(request, target) }

    suspend fun hear(request: JSONObject): JSONObject = suspendCancellableCoroutine { next ->
        val target = profile
        Dispatchers.IO.asExecutor().execute { next.resumeWith(runCatching { reply(request, target) }) }
    }

    suspend fun send(request: JSONObject, target: String = profile): JSONObject {
        val values = request.optJSONObject("values")
        val planned = request.text("action") in setOf("answer", "ask", "arrange", "job", "models") && values?.text("provider") == "chatgpt" &&
            values.text("endpoint") == planEndpoint && values.text("token").isEmpty()
        if (!planned) return call(request, target).also { reply -> reply.optJSONObject("github")?.let { github.keep(it, target) } }
        val token = renewal.withLock {
            check(!locked && profile == target)
            val saved = connections.plan(target) ?: error("ChatGPT にサインインしていません")
            val next = call(native("account", "command" to "token", "secret" to saved.token), target)
            connections.savePlan(target, next)
            check(next.text("signedOut").isEmpty()) { next.text("signedOut") }
            next.text("token")
        }
        check(!locked && profile == target)
        return call(request.with("values" to values!!.with("token" to token)), target)
    }

    suspend fun read(ask: JSONObject): JSONObject = withContext(Dispatchers.Main.immediate) {
        reading++
        try { call(ask, profile) } finally { reading-- }
    }

    fun run(block: suspend () -> Unit): Job = scope.launch {
        working++
        try { block() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { fail(failure.message ?: "操作できませんでした") }
        finally { working-- }
    }

    fun attempt(block: () -> Unit) {
        try { block() } catch (failure: Exception) { fail(failure.message ?: "操作できませんでした") }
    }

    suspend fun load() {
        val target = profile
        val look = call(screen("look"), target)
        val nextShell = call(screen("shell"), target)
        val nextBase = call(screen("base"), target)
        if (target != profile || locked) return
        Look.read(look)
        shell = nextShell
        val changed = base.text("autoLock") != nextBase.text("autoLock")
        base = nextBase
        if (changed) resetTimer()
        stamp++
    }

    private fun wear() {
        if (worker) return
        val app = getApplication<Application>()
        val doors = app.packageManager
        val front = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setPackage(app.packageName)
        val shown = doors.queryIntentActivities(front, 0).map { it.activityInfo.name }
        val next = "app.malakt.mobile." + Look.data.text("homeIcon").ifEmpty { "Home" }
        val turn = { name: String, state: Int ->
            doors.setComponentEnabledSetting(ComponentName(app.packageName, name), state, PackageManager.DONT_KILL_APP)
        }
        if (next !in shown) turn(next, PackageManager.COMPONENT_ENABLED_STATE_ENABLED)
        for (old in shown - next) turn(old, PackageManager.COMPONENT_ENABLED_STATE_DISABLED)
    }

    fun refresh() = run {
        call(edit("sweep"), profile)
        load()
        if (hasAlerts) updateAlarms(true)
        if (!mirrored) keepOldPhoto()
    }

    private suspend fun keepOldPhoto() {
        val target = profile
        val old = prefs.getString("wallpaper.$target", "").orEmpty()
        if (old.isEmpty()) return
        val kept = "scenes/${UUID.randomUUID()}/${File(old).nameWithoutExtension}.jpg"
        if (Look.scene == "photo" && File(old).exists()) {
            withContext(Dispatchers.IO) { keepPhoto(File(old), File(files, kept)) }
            if (locked || profile != target) return
            call(edit("put", "kind" to "settings", "id" to "", "key" to "Scene", "value" to OWN_SCENE + kept), target)
        }
        prefs.edit().remove("wallpaper.$target").apply()
        load()
    }

    fun renew() {
        if (!locked) refresh()
    }

    private fun tell(done: JSONObject) {
        val notice = done.text("notice")
        if (notice.isNotEmpty()) say(notice, if (done.optBoolean("undo")) ({ undo() }) else null)
    }

    fun undo() = act("undo")

    fun act(request: JSONObject, then: (JSONObject) -> Unit = {}) {
        layers.settle()
        run {
            val target = profile
            val done = call(request.with("op" to "act"), target)
            if (locked || target != profile) return@run
            tell(done)
            then(done)
            load()
            if (request.text("act") == "app_icon" || request.text("key") == "AppIcon") wear()
            if (hasAlerts) updateAlarms(true)
        }
    }

    fun act(name: String, vararg entries: Pair<String, Any?>, then: (JSONObject) -> Unit = {}) = act(edit(name, *entries), then)

    suspend fun save(source: JSONObject, values: Map<String, String>): JSONObject {
        val done = send(native("save", "kind" to source.text("kind"), "id" to source.opt("id"), "original" to source.getJSONObject("values"), "values" to values))
        load()
        return done
    }

    fun keyText(name: String) = shortcuts.text(name).ifEmpty { defaultKeys.getValue(name) }

    fun bind(name: String, key: String) {
        shortcuts = if (name.isEmpty()) JSONObject() else JSONObject(shortcuts.toString()).put(name, key)
        prefs.edit().putString("shortcuts", shortcuts.toString()).apply()
    }

    fun shortcut(key: String): Boolean {
        val name = defaultKeys.keys.firstOrNull { keyText(it) == key } ?: return false
        when (name) {
            "新しいタブ" -> pickPane()
            "前のタブ" -> select((active + windows.size - 1) % windows.size)
            "次のタブ" -> select((active + 1) % windows.size)
            "タブを複製" -> copyWindow(active)
            "タブを閉じる" -> closeWindow(active)
            "設定" -> settings()
            "戻る" -> window.move(true)
            "進む" -> window.move(false)
            "ホーム" -> window.go(Place())
            "すべてのタスク" -> window.go(Place("list", "all"))
            "bot" -> window.go(Place("bot", base.text("mainBotId")))
            "通知" -> notices()
            "元に戻す" -> undo()
            "ターミナル" -> window.go(Place("terminal"))
            else -> if (window.place.kind == "terminal") window.terminal.act(name) else return false
        }
        return true
    }

    suspend fun updateAlarms(enabled: Boolean) {
        val target = profile
        val rows = if (enabled) send(native("alerts"), target).rows("alerts") else emptyList()
        withContext(Dispatchers.IO) { Alerts.apply(getApplication(), target, rows) }
    }

    fun schedule(enabled: Boolean) = run {
        updateAlarms(enabled)
        prefs.edit().putBoolean("alerts.$profile", enabled).apply()
        hasAlerts = enabled
    }

    fun verified(ok: Boolean) {
        proven?.let { then ->
            proven = null
            if (ok && !locked) then()
            return
        }
        val request = authentication ?: return
        authentication = null
        if (!ok || request.first != profile) return
        request.second?.let {
            if (!prefs.edit().putBoolean("lock.$profile", it).commit()) {
                fail("ロックの変更を保存できませんでした")
                return
            }
            lockEnabled = it
            BackgroundWork.schedule(getApplication())
        }
        if (mirrored && !lockEnabled) {
            run { send(far("open", "secret" to "", "lock" to false)) }
            lock()
            opened = true
            return
        }
        val closed = locked
        locked = false
        asks = false
        opened = true
        layers.unveil()
        awake = true
        resetTimer()
        if (closed) open()
    }

    fun resumed() {
        lockIfIdle()
        shown = true
        if (locked) return
        awake = true
        if (mirrored && following == null) follow(false)
        if (!Look.ready) return
        refresh()
        if (base.obj("jobs").optBoolean("os") && NotificationReader.ready) run { if (readNotices() > 0) load() }
    }

    fun background() {
        shown = false
        keep()
        awake = false
        remote.rest(false)
        Main.stopHttp()
        following?.cancel()
        following = null
        asks = locked && authentication == null
    }

    fun lock() {
        windows.forEach { it.terminal.stopPrograms() }
        keep()
        timer?.cancel()
        following?.cancel()
        layers.veil()
        locked = true
        opened = false
        asks = !shown && authentication == null
        awake = false
        remote.rest(false)
        sync.cancel()
    }

    private fun keep() {
        saveWindows()
        if (!locked) try { drafts.save() } catch (_: Exception) { fail("書きかけの文を残せませんでした") }
    }

    override fun onCleared() {
        if (!worker) {
            keep()
            halt()
        }
        super.onCleared()
    }

    private fun halt() {
        for ((profile, left) in away + (profile to talks.toMap())) for (talk in left.values) {
            if (!talk.running || talk.pc.isEmpty()) continue
            val request = native("stop", "id" to talk.id).toString()
            thread { Main.call(path(profile), request) }
        }
    }

    fun resetTimer() {
        timer?.cancel()
        used = clock()
        val limit = idleLimit
        if (opened && limit > 0) timer = scope.launch {
            delay(limit)
            expire()
        }
    }

    private val idleLimit get() = (base.text("autoLock").toLongOrNull() ?: 0) * 60_000L

    private fun expire() {
        if (lockEnabled) lock() else opened = false
    }

    fun lockIfIdle() {
        if (opened && idleLimit > 0 && clock() - used >= idleLimit) expire()
    }

    suspend fun pulse(manual: Boolean = false): Boolean {
        val target = profile
        if (!BackgroundWork.begin(target)) return false
        return try { runJobs(manual) } finally { BackgroundWork.finish(target) }
    }

    private suspend fun runJobs(manual: Boolean): Boolean {
        var success = true
        val target = profile
        val jobs = base.optJSONObject("jobs")?.takeIf { !mirrored } ?: return false
        for ((command, minutes) in listOf("tick" to 1, "daily" to 1, "routine" to 1, "watch" to jobs.optInt("interval", 15), "release" to 1440)) {
            if (!currentCoroutineContext().isActive || locked || target != profile || sync.phase.isNotEmpty()) return false
            if (worker && !BackgroundWork.allowed(getApplication(), target)) return false
            if (command == "watch" && !jobs.optBoolean("watch")) continue
            if (command == "release" && !jobs.optBoolean("refresh")) continue
            val key = "last.$target.$command"
            val now = System.currentTimeMillis()
            if (!(manual && command == "tick") && now - prefs.getLong(key, 0) < minutes * 60_000L) continue
            prefs.edit().putLong(key, now).apply()
            val ok = job(command, target)
            currentCoroutineContext().ensureActive()
            if (locked || target != profile || (worker && !BackgroundWork.allowed(getApplication(), target))) return false
            BackgroundWork.record(getApplication(), target, command, ok, why)
            if (!ok) {
                prefs.edit().putLong(key, now - minutes * 60_000L + 60_000L).apply()
                success = false
            }
        }
        return success
    }

    fun check(loud: Boolean = false) {
        val target = profile
        if (checking) return
        BackgroundWork.dismiss(getApplication(), target, "watch")
        scope.launch {
            val ok = job("watch", target)
            if (target != profile || locked) return@launch
            BackgroundWork.record(getApplication(), target, "watch", ok, why)
            if (loud && !ok) fail(why)
        }
    }

    suspend fun job(command: String, target: String, id: String = ""): Boolean {
        if (locked || target != profile) return false
        why = ""
        if (command == "watch") checking = true
        try {
            val values = if (command in setOf("watch", "routine", "icon", "daily")) connections.read(target)?.takeIf(::usable)?.json() ?: JSONObject() else JSONObject()
            if (command in setOf("routine", "daily")) values.put("bots", ownChoices().toString())
            values.put("id", id)
            if (command == "icon" && !values.has("endpoint")) return false
            if (command == "routine") values.put("pcSecret", pcSecret())
            if (command == "watch" && !mirrored) github.values(target).ifEmpty { error("GitHub に接続していません") }.forEach { (name, value) -> values.put(name, value) }
            val result = send(native("job", "command" to command, "values" to values), target)
            if (locked || profile != target) return false
            if (result.text("message").isNotBlank() && (command != "release" || result.optBoolean("changed"))) say(result.text("message"))
            if (!worker && result.optBoolean("changed")) load()
            told.remove(command)
            return true
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            why = failure.message.orEmpty()
            if (!locked && profile == target && command != "watch" && told.put(command, why) != why) fail(why)
            return false
        } finally {
            if (command == "watch") checking = false
            if (command == "routine") remote.ease()
        }
    }

    fun pcSecret() = runCatching { connections.linkKey }.getOrDefault("")

    suspend fun loadJobs() {
        shell = send(screen("shell"))
        base = send(screen("base"))
    }

    fun arrange(id: String, comment: Boolean) {
        if (!base.optBoolean(if (comment) "track" else "arrange") || id in arranging) return
        val target = profile
        arranging[id] = ""
        scope.launch {
            try {
                val served = Seat(this@Mobile).served()
                val connection = served.config ?: error("${served.name} の接続を設定してください")
                val result = send(native("arrange", "id" to id, "comment" to comment, "values" to connection.json()), target)
                arranging.remove(id)
                if (target == profile && !locked) {
                    if (result.optBoolean("changed")) say(result.text("bot") + "がタスクを更新しました")
                    load()
                }
            } catch (cancelled: CancellationException) {
                arranging.remove(id)
                throw cancelled
            } catch (failure: Exception) {
                arranging[id] = failure.message ?: "整えられませんでした"
            }
        }
    }

    fun select(index: Int) {
        if (index !in windows.indices) return
        active = index
        saveWindows()
    }

    fun addWindow(place: Place = Place()) {
        windows.add(Window(place))
        active = windows.lastIndex
        saveWindows()
    }

    fun copyWindow(index: Int) {
        windows.add(index + 1, windows[index].copied())
        active = index + 1
        saveWindows()
    }

    fun closeWindow(index: Int) {
        if (index !in windows.indices || windows.size < 2) return
        windows[index].terminal.stopPrograms()
        windows.removeAt(index)
        if (index < active || active > windows.lastIndex) active--
        saveWindows()
    }

    fun moveWindow(from: Int, to: Int) {
        if (from !in windows.indices || to !in windows.indices || from == to) return
        val shown = window
        windows.add(to, windows.removeAt(from))
        active = windows.indexOf(shown)
        saveWindows()
    }

    fun saveWindows() {
        if (worker || !prefs.getBoolean("resume.$profile", false)) return
        val record = json("active" to active, "windows" to windows.map { it.record() })
        prefs.edit().putString("windows.$profile", record.toString()).apply()
    }

    private fun restoreWindows() {
        val saved = if (prefs.getBoolean("resume.$profile", false)) JSONObject(prefs.getString("windows.$profile", "{}")!!) else JSONObject()
        val restored = saved.rows("windows").map { Window().restore(it) }.ifEmpty { listOf(Window()) }
        windows.forEach { it.terminal.stopPrograms() }
        windows.clear()
        windows.addAll(restored)
        active = saved.optInt("active").coerceIn(windows.indices)
    }

    fun resume(on: Boolean) {
        val change = prefs.edit().putBoolean("resume.$profile", on)
        if (!on) change.remove("windows.$profile")
        change.apply()
        if (on) saveWindows()
    }

    fun nameProfile(key: String, name: String) {
        if (name.isBlank()) return
        profiles = JSONObject(profiles.toString()).put(key, name.trim())
        prefs.edit().putString("names", profiles.toString()).apply()
    }

    fun forgetProfile(key: String) {
        profiles = JSONObject(profiles.toString()).also { it.remove(key) }
        prefs.edit().putString("names", profiles.toString()).remove("lock.$key").apply()
    }

    suspend fun joined(key: String, pc: JSONObject) {
        send(far("joined", "pc" to pc), key)
        prefs.edit().putBoolean("lock.$key", true).apply()
        change(key, pc.text("name"), true)
    }

    fun addProfile() {
        val names = profiles.keys().asSequence().map { profiles.text(it) }.toSet()
        val name = generateSequence(1) { it + 1 }.map { if (it == 1) "新しいプロファイル" else "新しいプロファイル $it" }.first { it !in names }
        selectProfile(UUID.randomUUID().toString(), name)
    }

    fun selectProfile(key: String, name: String = profiles.text(key)) = run { change(key, name) }

    suspend fun change(key: String, name: String, proven: Boolean = false) {
        if (proven) reach(key)
        layers.blur()
        if (proven || !mirrors(key)) call(screen("base"), key)
        keep()
        nameProfile(key, name)
        prefs.edit().putString("current", key).apply()
        BackgroundWork.stop(getApplication())
        BackgroundWork.schedule(getApplication())
        sync.cancel()
        remote.rest(true)
        remote.forget()
        plan.stop()
        github.cancel()
        Main.stopHttp()
        away[profile] = talks.filterValues { it.running }
        following?.cancel()
        far = JSONObject()
        profile = key
        Look.path = path
        Art.forget()
        lockEnabled = prefs.getBoolean("lock.$key", false)
        locked = !proven && if (lockEnabled) !opened else mirrored
        asks = false
        awake = !locked
        hasAlerts = prefs.getBoolean("alerts.$key", false)
        talks.clear()
        talks.putAll(away.remove(key).orEmpty().filterValues { it.held })
        arranging.clear()
        answers.clear()
        unsaved.clear()
        minds.clear()
        asked = prefs.getString("service.$key", "")!!
        layers.clear()
        restoreWindows()
        base = JSONObject()
        shell = JSONObject()
        Look.read(call(screen("look"), key))
        if (!locked) {
            drafts.load(key)
            if (proven || !mirrored) load()
            follow()
        }
        resetTimer()
        asks = locked
    }

    suspend fun <T> staged(uri: Uri, use: suspend (File) -> T): T {
        val folder = File(cache, UUID.randomUUID().toString()).apply { mkdir() }
        try {
            val file = withContext(Dispatchers.IO) {
                val raw = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
                val name = raw?.substringAfterLast('/')?.takeUnless { it.isBlank() || it == "." || it == ".." } ?: "file"
                File(folder, name).also { copy ->
                    checkNotNull(resolver.openInputStream(uri)).use { from -> copy.outputStream().use { from.copyTo(it) } }
                }
            }
            return use(file)
        } finally { folder.deleteRecursively() }
    }

    fun attach(uris: List<Uri>, id: String, schedule: Boolean = false) = run {
        for (uri in uris) staged(uri) { send(native("attach", "id" to id, "path" to it.absolutePath, "schedule" to schedule)) }
        load()
    }

    fun detach(id: String, parent: String, schedule: Boolean = false) = run {
        layers.settle()
        tell(send(native("detach", "id" to id, "parent" to parent, "schedule" to schedule)))
        load()
    }

    fun import(uri: Uri) = run {
        staged(uri) { file ->
            val key = UUID.randomUUID().toString()
            call(native("import", "path" to file.absolutePath), key)
            change(key, file.nameWithoutExtension)
        }
    }

    fun importTasks(uri: Uri, scope: String) = run {
        staged(uri) { file -> say(send(edit("import", "scope" to scope, "path" to file.absolutePath)).text("notice")) }
        load()
    }

    suspend fun <T> copied(request: JSONObject, use: suspend (File, JSONObject) -> T): T {
        val file = File(cache, UUID.randomUUID().toString())
        try { return use(file, send(request.with("path" to file.absolutePath))) } finally { file.delete() }
    }

    fun export(uri: Uri, request: JSONObject) = run {
        copied(request) { file, done ->
            withContext(Dispatchers.IO) { file.inputStream().use { from -> checkNotNull(resolver.openOutputStream(uri, "wt")).use { from.copyTo(it) } } }
            say(done.text("notice").ifEmpty { "保存しました。" })
        }
    }

    fun copy(text: String, notice: String) {
        getApplication<Application>().getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", text))
        say(notice)
    }

    fun clipboard(): String = getApplication<Application>().let { app ->
        app.getSystemService(ClipboardManager::class.java).primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(app)?.toString().orEmpty()
    }

    fun browse(url: String) {
        try {
            getApplication<Application>().startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (_: Exception) { fail("リンクを開けるアプリがありません") }
    }
}
