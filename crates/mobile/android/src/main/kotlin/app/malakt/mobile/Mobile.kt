package app.malakt.mobile

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.SystemClock
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.util.Base64
import androidx.compose.runtime.derivedStateOf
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
import java.util.concurrent.ConcurrentHashMap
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
import org.json.JSONArray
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

private val ASKED = setOf("repeat", "catch")

class Mobile(app: Application) : AndroidViewModel(app) {
    companion object { private val renewal = Mutex() }

    val prefs = app.getSharedPreferences("profiles", 0).also {
        Words.load(app)
        Buttons.load(app)
    }
    private val files = app.filesDir
    val cache: File = app.cacheDir
    private val resolver = app.contentResolver
    val connections = Connections(prefs)
    val layers by lazy { Layers(CoroutineScope(SupervisorJob() + AndroidUiDispatcher.Main)) }

    var profiles by mutableStateOf(JSONObject(prefs.getString("names", "{}")!!).let { if (it.has("data") || prefs.getBoolean("passed.data", false)) it else it.put("data", tr("デフォルト")) })
        private set
    var profile by mutableStateOf(prefs.getString("current", "data")!!)
        private set
    var hasAlerts by mutableStateOf(prefs.getBoolean("alerts.$profile", false))
        private set
    var lockEnabled by mutableStateOf(prefs.getBoolean("lock.$profile", false))
        private set
    private val kept = stillOpen()
    private val shut = mutableStateOf(if (lockEnabled) kept == null else mirrors(profile))
    var locked: Boolean
        get() = shut.value
        private set(on) {
            shut.value = on
            Main.holdHttp(on)
        }
    var greeting = (0 until 10_000).random()
        private set
    var sensitive by mutableStateOf(false)
    var authentication: Pair<String, Boolean?>? = null
    var switching by mutableStateOf<Boolean?>(null)
    var proven: (() -> Unit)? = null
    var asks by mutableStateOf(shut.value)
    var opened = kept != null
        private set
    var clock: () -> Long = SystemClock::elapsedRealtime
    private var used = 0L
    private var shown = false
    private var timer: Job? = null
    private var clocks: Job? = null
    private var rang = 0L
    private var pressed: Pair<String, String>? = null
    private val wishes = mutableListOf<Pair<JSONObject, Window>>()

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
    var tutorialOffered by mutableStateOf(false)
    var tutorialAim by mutableStateOf(false)
    private var spaces = emptySet<String>()
    var far by mutableStateOf(JSONObject())
        private set
    private var following: Job? = null
    var finishing = ""
    val taker = Taker(this)
    var offered = 0
    var triedTaking = 0
    val drafts = Drafts(app.noBackupFilesDir)
    val talks = mutableStateMapOf<String, Talk>()
    val shownMoves = mutableMapOf<String, Long>()
    private val away = HashMap<String, Map<String, Talk>>()
    val arranging = mutableStateMapOf<String, JSONObject>()
    val autos = mutableStateMapOf<String, JSONObject>()
    val answers = mutableStateListOf<Answer>()
    val sync = Sync(this)
    val agenda = Agenda(this, app)
    val remote = Remote(this)
    var awake by mutableStateOf(true)
        private set
    private val told = HashMap<String, String>()
    private val linked = mutableMapOf<String, Accounts>()
    private val sending = mutableMapOf<String, Traffic>()
    fun traffic(artifact: String) = sending.getOrPut("$profile.$artifact") { Traffic(this, artifact) }
    val accounts get() = linked.getOrPut(profile) { Accounts(this) }
    val plan = Plan(this)
    val github = Github(this)
    val lists = mutableStateMapOf<String, Listed>()
    val unsaved = mutableStateMapOf<String, Connection>()
    val minds = mutableStateMapOf<String, Mindset>()
    val catalog = derivedStateOf { offers() }
    val usual = derivedStateOf { placed(null) }
    val verdicts = ConcurrentHashMap<String, JSONObject>()
    val agentsHere = mutableStateMapOf<String, List<String>>()
    @Volatile var shelf = "" to emptyList<JSONObject>()
    var picking: Job? = null
    var fitting by mutableStateOf("")
    var unchosen: Pair<String, Seat>? = null
    private var asked by mutableStateOf(prefs.getString("service.$profile", "")!!)
    var wanted
        get() = asked
        set(next) {
            asked = next
            prefs.edit().putString("service.$profile", next).apply()
        }

    val fetched by lazy { Fetched(prefs) }
    val strip = Strip({ windows.map { it.key } }, { window.key }, ::settle)
    val windows = mutableStateListOf(Window())
    var active by mutableIntStateOf(0)
        private set
    val window get() = windows[active.coerceIn(windows.indices)]
    var naming by mutableStateOf("")
    var promoting = false
    var dressing = false
    val untouched = files.list().orEmpty().none { it.endsWith(".sqlite3") }

    var shortcuts by mutableStateOf(boundKeys(JSONObject(prefs.getString("shortcuts", "{}")!!)))
        private set

    val scope get() = viewModelScope
    val path get() = path(profile)
    private fun path(profile: String) = File(files, "$profile.sqlite3").absolutePath

    init {
        Main.holdHttp(locked)
        kept?.let { used = clock() - (System.currentTimeMillis() - it * 1000).coerceAtLeast(0) }
        Cookies.bind(this)
        File(cache, "open").deleteRecursively()
        restoreWindows()
        Look.path = path
        scope.launch { Art.warm() }
        NotificationReader.heard = { items -> scope.launch { if (base.obj("jobs").optBoolean("os")) hear(items) } }
        if (locked) scope.launch { runCatching {
            val look = call(screen("look"), profile)
            Art.warm()
            Look.read(look)
        } } else open()
    }

    private fun open() {
        try { drafts.load(profile) } catch (_: Exception) { fail(tr("書きかけの文を開けませんでした")) }
        if (mirrored) follow() else refresh()
    }

    private fun follow(fresh: Boolean = true) {
        following?.cancel()
        if (fresh) {
            far = JSONObject()
            offered = 0
            triedTaking = 0
        }
        if (!mirrored || locked) return
        val target = profile
        following = scope.launch {
            var seen = 0L
            var shown = ""
            var linked = ""
            while (target == profile && !locked) {
                try {
                    var news = hear(far("wait", "after" to seen))
                    if (news.text("state") == "closed") {
                        news = send(far("open", "secret" to pcSecret(), "lock" to true), target)
                        Art.expire()
                    }
                    if (target != profile || locked) return@launch
                    seen = news.getLong("revision")
                    if (news.optBoolean("bare") && !pcUnguarded) layers.clear()
                    if (news.toString() != far.toString()) {
                        accounts.hears(far.obj("ties"), news.obj("ties"))
                        far = news
                        heardOffer()
                    }
                    val name = news.text("name")
                    if (name.isNotEmpty() && name != profiles.text(target)) nameProfile(target, name)
                    val link = "${news.optLong("opened")}.${news.optBoolean("open")}"
                    if (link != linked) {
                        linked = link
                        if (news.optBoolean("open")) askMinds()
                    }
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

    private var fed = ""
    private val took = mutableMapOf<String, Long>()

    var nudges by mutableIntStateOf(0)
        private set

    fun nudge() { nudges++ }

    fun why(failure: Exception): String {
        if (failure !is Away) return failure.message.orEmpty()
        nudge()
        return ""
    }

    fun fail(failure: Exception, otherwise: String) {
        if (failure is Away) nudge() else fail(failure.message ?: otherwise)
    }

    private val unsaid = mutableMapOf<String, List<String>>()

    fun fail(text: String, aloud: Boolean = false) {
        if (text.isEmpty()) return
        if (aloud || !locked) layers.say(text)
        unsaid[profile] = unsaid[profile].orEmpty() + text
        record()
    }

    fun record() {
        if (locked) return
        val target = profile
        val texts = unsaid.remove(target) ?: return
        scope.launch {
            try {
                if (texts.count { call(native("fault", "text" to it), target).optBoolean("made") } > 0) load()
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { unsaid[target] = unsaid[target].orEmpty() + texts }
        }
    }

    private fun reply(request: JSONObject, target: String): JSONObject {
        val answer = JSONObject(Main.call(path(target), request.toString()))
        if (answer.has("error")) {
            val why = answer.text("error")
            if (answer.optBoolean("away")) throw Away(why) else error(why)
        }
        Art.gather(path(target), answer)
        return answer
    }

    private suspend fun call(request: JSONObject, target: String): JSONObject = offMain { reply(request, target) }

    suspend fun hear(request: JSONObject): JSONObject = withContext(Dispatchers.Main.immediate) {
        suspendCancellableCoroutine { next ->
            val target = profile
            Dispatchers.IO.asExecutor().execute { next.resumeWith(runCatching { reply(request, target) }) }
        }
    }

    private fun unpaid(values: JSONObject) =
        values.text("provider") == "chatgpt" && values.text("endpoint") == planEndpoint && values.text("token").isEmpty()

    private fun plans(request: JSONObject) =
        request.text("action") in setOf("answer", "ask", "arrange", "job", "models", "usage") && request.optJSONObject("values")?.let(::unpaid) == true

    private fun bots(request: JSONObject) =
        if (request.text("action") == "job") JSONObject(request.optJSONObject("values")?.text("bots").orEmpty().ifEmpty { "{}" }) else JSONObject()

    private fun planning(request: JSONObject) = bots(request).let { bots -> bots.keys().asSequence().filter { unpaid(bots.getJSONObject(it)) }.toList() }

    fun signed(request: JSONObject, token: String): JSONObject {
        val (bots, planning) = bots(request) to planning(request)
        for (bot in planning) bots.getJSONObject(bot).put("token", token)
        var filled = request.getJSONObject("values")
        if (plans(request)) filled = filled.with("token" to token)
        if (planning.isNotEmpty()) filled = filled.with("bots" to bots.toString())
        return request.with("values" to filled)
    }

    private suspend fun renewed(target: String): String = renewal.withLock {
        check(!locked && profile == target)
        val saved = connections.plan(target) ?: error(tr("ChatGPT にサインインしていません"))
        val next = call(native("account", "command" to "token", "secret" to saved.token), target)
        connections.savePlan(target, next)
        check(next.text("signedOut").isEmpty()) { next.text("signedOut") }
        next.text("token")
    }

    suspend fun send(request: JSONObject, target: String = profile): JSONObject {
        val planned = plans(request)
        if (!planned && planning(request).isEmpty()) {
            val had = github.values(target)["github"]
            return call(request, target).also { reply -> reply.optJSONObject("github")?.let { if (github.values(target)["github"] == had) github.keep(it, target) } }
        }
        val token = try { renewed(target) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            if (planned) throw failure
            check(!locked && profile == target)
            return call(request, target)
        }
        check(!locked && profile == target)
        return call(signed(request, token), target)
    }

    suspend fun read(ask: JSONObject, shown: JSONObject? = null): JSONObject = withContext(Dispatchers.Main.immediate) {
        reading++
        try {
            val next = call(ask, profile)
            if (shown != null && withContext(Dispatchers.Default) { next.toString() == shown.toString() }) shown else next
        } finally { reading-- }
    }

    fun run(block: suspend () -> Unit): Job = runUncounted {
        working++
        try { block() } finally { working-- }
    }

    fun runUncounted(block: suspend () -> Unit): Job = scope.launch {
        try { block() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { fail(failure, tr("操作できませんでした")) }
    }

    fun attempt(block: () -> Unit) {
        try { block() } catch (failure: Exception) { fail(failure, tr("操作できませんでした")) }
    }

    fun feed() {
        if (!base.optBoolean("feeds") || mirrored || locked) return
        val target = profile
        scope.launch { runCatching { send(json("feed" to "open", "secret" to pcSecret(), "lock" to lockEnabled), target) } }
        if (fed == target) return
        fed = target
        scope.launch { try { followEdits(target) } finally { if (fed == target) fed = "" } }
    }

    private suspend fun followEdits(target: String) {
        var seen = 0L
        while (target == profile && !locked && base.optBoolean("feeds")) {
            try {
                val news = hear(json("feed" to "wait", "after" to seen, "took" to (took[target] ?: 0L)))
                if (target != profile || locked) return
                val before = took[target] ?: 0L
                for (call in news.rows("called")) if (call.getLong("at") > before) answer(Answer(call.text("task"), call.text("comment"), call.text("bot")))
                took[target] = maxOf(before, news.getLong("at"))
                if (news.getLong("at") <= seen) continue
                load()
                seen = news.getLong("at")
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { delay(2000) }
        }
    }

    suspend fun load() {
        val target = profile
        val look = call(screen("look"), target)
        val nextShell = call(screen("shell"), target)
        val nextBase = call(screen("base"), target)
        Art.warm()
        if (target != profile || locked) return
        Look.read(look)
        val nextSpaces = nextShell.rows("workspaces").map { it.text("id") }.toSet()
        val gone = spaces - nextSpaces
        spaces = nextSpaces
        shell = nextShell
        if (gone.isNotEmpty()) for (window in windows) window.leave(gone)
        val changed = base.text("autoLock") != nextBase.text("autoLock")
        base = nextBase
        if (changed) arm()
        stamp++
        feed()
        if (nextBase.optBoolean("away") && finishing != target) {
            finishing = target
            finishHand()
        }
        awaitClock()
        seatsMoved(target)?.let {
            if (target != profile || locked) return@let
            keepSeats(it)
            for (talk in talks.values) if (!talk.running) talk.repick()
        }
        promoteAi()
        showLook()
        agenda.soon()
        if (hasAlerts) tellNews()
    }

    fun keepSeats(seats: JSONObject) {
        base = base.with("seats" to seats)
    }

    private suspend fun tellNews(quiet: Boolean = false) {
        val target = profile
        val place = window.place
        val chat = if (place.kind == "bot") talks["${window.key}.${bot(place.id)?.text("id") ?: place.id}"]?.id.orEmpty() else ""
        val open = if (shown) listOf(window.task, chat).filter { it.isNotEmpty() } else emptyList()
        val rows = send(native("news", "quiet" to quiet, "open" to open), target).rows("news")
        offMain { Alerts.tell(getApplication(), target, rows) }
    }

    fun opens(profile: String, id: String) {
        if (!profiles.has(profile)) return
        pressed = profile to id
        openPressed()
    }

    fun wish(to: JSONObject, window: Window) {
        if (!locked) go(to, window) else if (to.text("go") != "lock") wishes.add(to to window)
    }

    private fun openWished() = run {
        if (wishes.isEmpty() && talks.values.none { it.waits }) return@run
        val target = profile
        if (shell.length() == 0) load()
        if (locked || target != profile) return@run
        for (talk in talks.values) if (!talk.running) talk.sit()
        val due = wishes.toList()
        wishes.clear()
        for ((to, window) in due) if (window in windows) wish(to, window)
    }

    private fun openPressed() = run {
        val wanted = pressed ?: return@run
        if (wanted.first != profile) change(wanted.first, profiles.text(wanted.first))
        if (locked || pressed != wanted) return@run
        pressed = null
        if (shell.length() == 0) load()
        val row = read(screen("notices", "id" to wanted.second)).rows("rows").firstOrNull { it.text("id") == wanted.second } ?: return@run
        layers.clear()
        act("read_notice", "id" to wanted.second)
        row.optJSONObject("go")?.let { go(it) }
    }

    suspend fun clockChanged() {
        load()
        if (hasAlerts) updateAlarms(true)
    }

    private fun awaitClock() {
        val at = base.optLong("clockAt")
        clocks?.cancel()
        if (at > 0 && at != rang) clocks = scope.launch {
            withContext(Dispatchers.Default) { delay((at - System.currentTimeMillis()).coerceAtLeast(0) + 50) }
            if (locked) return@launch
            rang = at
            run {
                Chime.heard(this@Mobile, send(native("clock")))
                clockChanged()
            }
        }
    }

    fun wear() {
        val app = getApplication<Application>()
        val doors = app.packageManager
        val front = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setPackage(app.packageName)
        val shown = doors.queryIntentActivities(front, 0).map { it.activityInfo.name }
        val next = "app.malakt.mobile." + Look.mark.text("homeIcon").ifEmpty { "Home" }
        val turn = { name: String, state: Int ->
            doors.setComponentEnabledSetting(ComponentName(app.packageName, name), state, PackageManager.DONT_KILL_APP)
        }
        if (next !in shown) turn(next, PackageManager.COMPONENT_ENABLED_STATE_ENABLED)
        for (old in shown - next) turn(old, PackageManager.COMPONENT_ENABLED_STATE_DISABLED)
    }

    fun speak(code: String) {
        Words.choose(getApplication(), code)
        run {
            load()
            if (hasAlerts) updateAlarms(true)
        }
    }

    fun resize(size: Int) = Buttons.choose(getApplication(), size)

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
            offMain { keepPhoto(File(old), File(files, kept)) }
            if (locked || profile != target) return
            call(edit("put", "kind" to "settings", "id" to "", "key" to "Scene", "value" to OWN_SCENE + kept), target)
        }
        prefs.edit().remove("wallpaper.$target").apply()
        load()
    }

    fun renew() {
        if (!locked) refresh()
    }

    fun undo() = act("undo")

    fun askUndo(redo: Boolean) = act("ask_undo", "redo" to redo) { confirmUndo(redo, it) }

    private fun confirmUndo(redo: Boolean, asked: JSONObject) {
        val question = asked.text("question")
        if (question.isEmpty()) return
        val action = if (redo) tr("やり直す") else tr("元に戻す")
        layers.confirm(action, question, action) {
            act(if (redo) "redo" else "undo", "step" to asked.opt("step")) { confirmUndo(redo, it) }
        }
    }

    fun act(request: JSONObject, then: (JSONObject) -> Unit = {}) {
        run {
            val target = profile
            val done = call(request.with("op" to "act"), target)
            if (locked || target != profile) return@run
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
            "前のタブ" -> select(strip.step(active, -1))
            "次のタブ" -> select(strip.step(active, 1))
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
            else -> if (window.place.tabbed) window.terminal.act(name) else return false
        }
        return true
    }

    suspend fun updateAlarms(enabled: Boolean) {
        val target = profile
        val rows = if (enabled) send(native("alerts"), target).rows("alerts").map { voiced(it, target) } else emptyList()
        offMain { Alerts.apply(getApplication(), target, rows) }
    }

    private suspend fun voiced(row: JSONObject, target: String): JSONObject {
        if (!row.has("sound")) return row.with("sound" to Alerts.USUAL)
        val name = row.text("sound")
        if (name.isEmpty()) return row
        val file = File(Alerts.sounds(getApplication(), target), name)
        if (!file.exists()) {
            val made = File(file.parentFile, UUID.randomUUID().toString())
            try {
                offMain { made.parentFile?.mkdirs() }
                send(native("clock_sound", "owner" to row.text("owner"), "field" to row.text("field"), "path" to made.absolutePath), target)
                check(made.renameTo(file))
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) {
                made.delete()
                return row.with("sound" to Alerts.USUAL)
            }
        }
        return row.with("sound" to file.absolutePath)
    }

    fun schedule(enabled: Boolean) = run {
        updateAlarms(enabled)
        if (enabled) tellNews(true)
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
                fail(tr("ロックの変更を保存できませんでした"), aloud = true)
                return
            }
            lockEnabled = it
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
        unsaid[profile]?.forEach(layers::say)
        record()
        awake = true
        resetTimer()
        remember()
        if (closed) open()
        openWished()
        openPressed()
    }

    fun stillOpen(): Long? {
        val at = prefs.getLong("session.used", 0)
        if (at <= 0) return null
        val held = path(profile)
        return at.takeIf { JSONObject(Main.call(held, json("reopen" to held, "used" to at).toString())).optBoolean("open") }
    }

    fun remember() {
        if (opened) prefs.edit().putLong("session.used", (System.currentTimeMillis() - (clock() - used)) / 1000).apply()
    }

    private fun end() {
        opened = false
        prefs.edit().remove("session.used").apply()
    }

    fun resumed() {
        lockIfIdle()
        shown = true
        if (locked) return
        awake = true
        if (mirrored && following == null) follow(false)
        if (!Look.ready) return
        refresh()
        if (base.obj("jobs").optBoolean("os")) hear(NotificationReader.present())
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
        keep()
        timer?.cancel()
        following?.cancel()
        layers.veil()
        if (!locked) greeting++
        locked = true
        end()
        asks = !shown && authentication == null
        awake = false
        remote.rest(false)
        sync.cancel()
        forget()
    }

    private fun answerable(base: JSONObject) = base.with("jobs" to base.obj("jobs").with().also { it.remove("waiting") }).also { it.remove("mainBot") }

    private fun forget() {
        shell = JSONObject()
        base = answerable(base)
        minds.clear()
        for (talk in talks.values) talk.forget()
        Pictures.forget()
        val held = path
        thread {
            File(cache, "open").deleteRecursively()
            val said = JSONObject(Main.call(held, json("forget" to held).toString()))
            if (said.has("error")) scope.launch { fail(said.text("error")) }
        }
    }

    private fun keep() {
        saveWindows()
        remember()
        if (!locked) try { drafts.save() } catch (_: Exception) { fail(tr("書きかけの文を残せませんでした")) }
    }

    override fun onCleared() {
        NotificationReader.heard = null
        agenda.close()
        Cookies.bind(null)
        keep()
        halt()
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
        used = clock()
        arm()
    }

    private fun arm() {
        timer?.cancel()
        val limit = idleLimit
        if (opened && limit > 0) timer = scope.launch {
            delay(limit - (clock() - used))
            expire()
        }
    }

    private val idleLimit get() = (base.text("autoLock").toLongOrNull() ?: 0) * 60_000L

    private fun expire() {
        if (lockEnabled) lock() else end()
    }

    suspend fun greeter(): JSONObject? {
        val held = path
        val said = offMain { JSONObject(Main.call(held, json("greeter" to held).toString())) }
        if (said.has("error")) {
            fail(said.text("error"))
            return null
        }
        said.optJSONObject("art")?.let(Art::keep)
        return said
    }

    fun lockIfIdle() {
        if (opened && idleLimit > 0 && clock() - used >= idleLimit) expire()
    }

    suspend fun pulse(): Boolean {
        val target = profile
        if (!Checks.begin(target)) return false
        return try { runJobs() } finally { Checks.finish(target) }
    }

    private suspend fun runJobs(): Boolean {
        var success = true
        val target = profile
        val jobs = base.optJSONObject("jobs")?.takeIf { !mirrored } ?: return false
        for ((command, minutes) in listOf("tick" to 1, "daily" to 1, "routine" to 1, "repeat" to 0, "catch" to 0, "watch" to 1, "pr" to 5, "release" to 1440)) {
            if (!currentCoroutineContext().isActive || locked || target != profile || sync.phase.isNotEmpty()) return false
            if (command == "watch" && !jobs.optBoolean("watch")) continue
            if (command in ASKED && waiting(command) == null) continue
            if (command == "release" && !jobs.optBoolean("refresh")) continue
            val key = "last.$target.$command"
            val now = System.currentTimeMillis()
            if (now - prefs.getLong(key, 0) < minutes * 60_000L) continue
            prefs.edit().putLong(key, now).apply()
            if (command == "watch" && !due(target)) continue
            val ok = job(command, target)
            currentCoroutineContext().ensureActive()
            if (locked || target != profile) return false
            if (!ok) {
                prefs.edit().putLong(key, now - minutes * 60_000L + 60_000L).apply()
                success = false
            }
        }
        return success
    }

    private suspend fun due(target: String) = try {
        send(native("job", "command" to "settings", "values" to JSONObject()), target).optBoolean("due")
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { false }

    fun check(loud: Boolean = false) {
        val target = profile
        if (checking) return
        scope.launch {
            val ok = job("watch", target)
            if (target != profile || locked) return@launch
            if ((loud || mirrored) && !ok) fail(why)
        }
    }

    fun readPr(id: String) {
        told.remove("pr")
        scope.launch { job("pr", profile, id) }
    }

    suspend fun job(command: String, target: String, id: String = ""): Boolean {
        if (locked || target != profile) return false
        why = ""
        if (command == "watch") checking = true
        if (command in ASKED) waiting(command)?.let { autos[command] = it }
        if (command == "watch" && !mirrored) autos[command] = json("title" to tr("定期チェック"))
        try {
            val asks = command in ASKED + setOf("watch", "routine", "icon", "daily", "pr")
            val values = if (asks) standing()?.takeIf(::usable)?.json() ?: JSONObject() else JSONObject()
            if (asks && command != "icon") values.put("bots", ownChoices().toString())
            values.put("id", id)
            if (command == "icon" && !values.has("endpoint")) return false
            if (asks) values.put("pcSecret", pcSecret())
            if (command in setOf("watch", "pr") && !mirrored) github.values(target).forEach { (name, value) -> values.put(name, value) }
            val result = send(native("job", "command" to command, "values" to values), target)
            if (locked || profile != target) return false
            if (result.optBoolean("changed")) load()
            told.remove(command)
            return true
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            why = failure.message.orEmpty()
            if (!locked && profile == target && command != "watch" && told.put(command, why) != why) fail(why)
            if (command == "watch" && !mirrored) note("watch", emptyList(), why, target)
            return false
        } finally {
            autos.remove(command)
            if (command == "watch") checking = false
            if (command == "routine" || command in ASKED) remote.ease()
        }
    }

    private fun waiting(command: String) = base.optJSONObject("jobs")?.optJSONObject("waiting")?.optJSONObject(command)

    private suspend fun note(kind: String, tasks: List<String>, why: String, target: String) {
        if (locked || profile != target || why.isBlank()) return
        try {
            send(native("run_failed", "kind" to kind, "tasks" to tasks, "why" to why), target)
            if (!locked && profile == target) load()
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { fail(failure, tr("実行の記録を残せませんでした")) }
    }

    fun forgive(id: String) = run {
        send(native("run_seen", "id" to id))
        load()
    }

    fun again(id: String) = run {
        val target = profile
        val made = send(native("run_again", "id" to id))
        load()
        if (mirrored) return@run
        when (val kind = made.text("kind")) {
            "watch" -> check()
            "arrange", "track" -> for (task in made.rows("tasks")) {
                arranging.remove(task.text("id"))
                arrange(task.text("id"), kind == "track")
            }
            else -> job(kind, target)
        }
    }

    fun pcSecret() = runCatching { connections.linkKey }.getOrDefault("")

    suspend fun loadJobs() {
        shell = send(screen("shell"))
        base = send(screen("base"))
    }

    fun handed(id: String): JSONObject = (if (mirrored) far.optJSONObject("autos")?.optJSONObject("tasks")?.optJSONObject(id) else arranging[id]) ?: JSONObject()

    fun hand(command: String, id: String) {
        if (!mirrored && command != "undo") {
            arranging.remove(id)
            return arrange(id, command == "track")
        }
        run {
            send(native("handed", "command" to command, "id" to id))
            load()
        }
    }

    fun arrange(id: String, comment: Boolean) {
        val kind = if (comment) "track" else "arrange"
        if (!base.optBoolean(kind) || arranging[id]?.optBoolean("busy") == true) return
        val target = profile
        arranging[id] = json("kind" to kind, "busy" to true)
        val label = if (comment) tr("コメントからの更新") else tr("タスクの整理")
        scope.launch {
            val title = runCatching { read(screen("task", "id" to id)).text("title") }.getOrDefault("")
            autos[id] = json("title" to "$label: $title", "task" to id)
            try {
                val served = Seat(this@Mobile).served()
                val connection = served.config ?: error(tr("{name} の接続を設定してください", "name" to served.name))
                val values = connection.json().with("pcSecret" to pcSecret())
                if (!comment) github.values(target).forEach { (name, value) -> values.put(name, value) }
                val result = send(native("arrange", "id" to id, "comment" to comment, "values" to values), target)
                arranging.remove(id)
                if (target == profile && !locked) {
                    load()
                }
            } catch (cancelled: CancellationException) {
                arranging.remove(id)
                throw cancelled
            } catch (failure: Exception) {
                val why = failure.message ?: tr("整えられませんでした")
                arranging[id] = json("kind" to kind, "why" to why)
                if (target == profile) note(kind, listOf(id), why, target)
            } finally {
                autos.remove(id)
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
        if (strip.groups.isEmpty()) storeWindows() else strip.tidy()
    }

    private fun settle(order: List<String>, chosen: String, closed: List<String>) {
        if (closed.isNotEmpty() && closed.size == windows.size) windows.add(Window())
        val at = windows.indexOfFirst { it.key == chosen }.coerceAtLeast(0)
        val before = windows.take(at).count { it.key !in closed }
        val next = windows.filter { it.key !in closed }.sortedBy { window -> order.indexOf(window.key).let { if (it < 0) order.size else it } }
        if (next != windows.toList()) {
            windows.clear()
            windows.addAll(next)
        }
        active = next.indexOfFirst { it.key == chosen }.takeIf { it >= 0 } ?: before.coerceAtMost(next.lastIndex)
        storeWindows()
    }

    private fun storeWindows() {
        for (one in windows) {
            for ((key, talk) in talks) if (key == "${one.key}.${talk.bot}" && talk.id.isNotEmpty()) one.chats[talk.bot] = talk.id
        }
        val keys = windows.map { it.key }
        val groups = strip.groups.map { group -> group.with("tabs" to group.strings("tabs").map(keys::indexOf).filter { it >= 0 }.map(Int::toString)) }
        val record = json("active" to active, "windows" to windows.map { it.record() }, "groups" to groups)
        prefs.edit().putString("windows.$profile", record.toString()).apply()
    }

    private fun restoreWindows() {
        val saved = JSONObject(prefs.getString("windows.$profile", "{}")!!)
        val restored = saved.rows("windows").map { Window().restore(it) }.ifEmpty { listOf(Window()) }
        windows.clear()
        windows.addAll(restored)
        active = saved.optInt("active").coerceIn(windows.indices)
        strip.restore(saved.rows("groups").map { group ->
            group.with("tabs" to group.strings("tabs").mapNotNull { windows.getOrNull(it.toInt())?.key })
        })
        fetched.wake(profile)
    }

    fun nameProfile(key: String, name: String) {
        if (name.isBlank()) return
        profiles = JSONObject(profiles.toString()).put(key, name.trim())
        prefs.edit().putString("names", profiles.toString()).apply()
    }

    fun forgetProfile(key: String) {
        profiles = JSONObject(profiles.toString()).also { it.remove(key) }
        prefs.edit().putString("names", profiles.toString()).remove("lock.$key").remove("fetched.$key").remove("cookies.seen.$key").apply()
    }

    suspend fun joined(key: String, pc: JSONObject) {
        send(far("joined", "pc" to pc), key)
        prefs.edit().putBoolean("lock.$key", true).apply()
        change(key, pc.text("name"), true)
    }

    suspend fun passed(said: JSONObject) {
        val old = profile
        val next = said.text("profile")
        keep()
        updateAlarms(false)
        val editor = prefs.edit()
        for ((name, value) in prefs.all) {
            val parts = name.split(".")
            if (old !in parts || parts[0] in setOf("ai", "secret")) continue
            val moved = parts.joinToString(".") { if (it == old) next else it }
            when (value) {
                is String -> editor.putString(moved, value)
                is Boolean -> editor.putBoolean(moved, value)
                is Int -> editor.putInt(moved, value)
                is Long -> editor.putLong(moved, value)
                is Float -> editor.putFloat(moved, value)
            }
        }
        editor.putBoolean("lock.$next", true).putBoolean("passed.$old", true).remove("alerts.$old").apply()
        drafts.copy(old, next)
        change(next, said.text("name"), true)
        forgetProfile(old)
    }

    suspend fun goHome() {
        val key = profiles.keys().asSequence().filterNot(::mirrors).minByOrNull { it != "data" }
        change(key ?: UUID.randomUUID().toString(), if (key == null) tr("デフォルト") else profiles.text(key))
    }

    fun addProfile(name: String) {
        if (adding) return
        adding = true
        run { try { change(UUID.randomUUID().toString(), name) } finally { adding = false } }
    }

    fun addProfile() {
        val names = profiles.keys().asSequence().map { profiles.text(it) }.toSet()
        val name = generateSequence(1) { it + 1 }.map { if (it == 1) tr("新しいプロファイル") else tr("新しいプロファイル {n}", "n" to it) }.first { it !in names }
        selectProfile(UUID.randomUUID().toString(), name)
    }

    fun selectProfile(key: String, name: String = profiles.text(key)) = run { change(key, name) }

    private var adding = false

    suspend fun change(key: String, name: String, proven: Boolean = false) {
        if (proven && mirrors(key)) reach(key)
        layers.blur()
        if (proven || !mirrors(key)) call(screen("base"), key)
        val look = runCatching { call(screen("look"), key) }.getOrNull()
        look?.let { prepareBackdrop(getApplication(), it) }
        val words = Words.heard(getApplication(), key)
        keep()
        nameProfile(key, name)
        prefs.edit().putString("current", key).apply()
        sync.cancel()
        val rested = remote.rest(true)
        remote.forget()
        plan.stop()
        github.cancel()
        Main.stopHttp()
        away[profile] = talks.filterValues { it.running }
        following?.cancel()
        far = JSONObject()
        profile = key
        Words.take(words)
        Look.path = path
        Art.expire()
        lockEnabled = prefs.getBoolean("lock.$key", false)
        locked = !proven && if (lockEnabled) !opened else mirrored
        asks = false
        awake = !locked
        hasAlerts = prefs.getBoolean("alerts.$key", false)
        talks.clear()
        talks.putAll(away.remove(key).orEmpty().filterValues { it.held })
        arranging.clear()
        autos.clear()
        answers.clear()
        unsaved.clear()
        minds.clear()
        wishes.clear()
        asked = prefs.getString("service.$key", "")!!
        layers.clear()
        restoreWindows()
        base = JSONObject()
        shell = JSONObject()
        spaces = emptySet()
        look?.let(Look::read)
        if (!locked) {
            drafts.load(key)
            if (proven) {
                rested.join()
                if (mirrored) reach(key)
            }
            if (proven || !mirrored) load()
            follow()
        }
        resetTimer()
        asks = locked
    }

    suspend fun <T> staged(uri: Uri, use: suspend (File) -> T): T {
        val folder = File(cache, UUID.randomUUID().toString()).apply { mkdir() }
        try {
            val file = offMain {
                val raw = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null } ?: uri.lastPathSegment.takeIf { uri.scheme == "file" }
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
        send(native("detach", "id" to id, "parent" to parent, "schedule" to schedule))
        load()
    }

    fun import(uri: Uri) = run {
        staged(uri) { file ->
            val key = UUID.randomUUID().toString()
            call(native("import", "path" to file.absolutePath), key)
            change(key, file.nameWithoutExtension)
        }
    }

    fun importRules(uris: List<Uri>, workspace: String?) = run {
        val files = JSONArray()
        for (uri in uris) staged(uri) { file ->
            val data = offMain { Base64.encodeToString(file.readBytes(), Base64.NO_WRAP) }
            files.put(json("name" to file.name, "folder" to parentName(uri), "data" to data))
        }
        send(edit("import_rules", "workspace" to workspace, "files" to files))
        load()
    }

    private fun parentName(uri: Uri): String {
        val path = if (DocumentsContract.isDocumentUri(getApplication<Application>(), uri)) DocumentsContract.getDocumentId(uri) else uri.path.orEmpty()
        return path.substringAfter(':').split('/').dropLast(1).lastOrNull().orEmpty()
    }

    fun importTasks(uri: Uri, scope: String) = run {
        staged(uri) { file -> send(edit("import", "scope" to scope, "path" to file.absolutePath)) }
        load()
    }

    suspend fun <T> copied(request: JSONObject, use: suspend (File, JSONObject) -> T): T {
        val file = File(cache, UUID.randomUUID().toString())
        try { return use(file, send(request.with("path" to file.absolutePath))) } finally { file.delete() }
    }

    fun export(uri: Uri, request: JSONObject) = run {
        copied(request) { file, done ->
            offMain { file.inputStream().use { from -> checkNotNull(resolver.openOutputStream(uri, "wt")).use { from.copyTo(it) } } }
        }
    }

    fun copy(text: String) {
        getApplication<Application>().getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", text))
    }

    fun clipboard(): String = getApplication<Application>().let { app ->
        app.getSystemService(ClipboardManager::class.java).primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(app)?.toString().orEmpty()
    }

    fun browse(url: String) {
        try {
            getApplication<Application>().startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (_: Exception) { fail(tr("リンクを開けるアプリがありません")) }
    }
}
