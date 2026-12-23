package app.malakt.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import org.json.JSONObject

val allowances = listOf(
    "tools" to "タスクの読み取り", "expanded_read" to "予定・記録・設定の読み取り", "propose" to "変更",
    "expanded_write" to "設定・削除の変更", "gh" to "GitHub", "style" to "会話の装飾", "include" to "bot の指示", "policy" to "AI のルール",
)
private val usual = setOf("tools", "expanded_read", "propose", "expanded_write", "gh", "include", "policy")

val efforts = listOf("default" to "標準", "low" to "low", "medium" to "medium", "high" to "high", "xhigh" to "xhigh", "max" to "max")

class Talk(private val m: Mobile, val bot: String) {
    var id by mutableStateOf("")
        private set
    var form by mutableStateOf<JSONObject?>(null)
        private set
    var page by mutableStateOf("")
    var running by mutableStateOf(false)
        private set
    var since by mutableLongStateOf(0L)
        private set
    var sent by mutableStateOf("")
        private set
    var fault by mutableStateOf("")
    var output by mutableStateOf("")
        private set
    var usage by mutableStateOf("")
        private set
    var steps by mutableStateOf(emptyList<JSONObject>())
        private set
    var asks by mutableStateOf<JSONObject?>(null)
        private set
    val pcs get() = form?.rows("pcs").orEmpty()
    val pc get() = form?.obj("values")?.text("pc").orEmpty()
    val about = mutableStateListOf<JSONObject>()
    val opened = mutableStateListOf<Int>()
    private var workspace = ""
    var routine = ""
        private set
    private var always = emptySet<String>()
    private var fresh = false
    private var job: Job? = null
    private var round = 0
    private val key = "talk.${m.profile}.$bot"
    private val own get() = "$key.$id".takeIf { !form?.rows("history").isNullOrEmpty() }
    var pick by mutableStateOf(kept(key))
        private set

    val held get() = running || fault.isNotEmpty()
    val draft get() = if (form?.rows("history").isNullOrEmpty()) "chat:$bot" else "chat:$id"
    val history get() = form?.rows("rows").orEmpty()
    val pending get() = form?.optJSONObject("pending")

    private fun kept(name: String) = JSONObject(m.prefs.getString(name, null) ?: "{}")

    private fun picked(): JSONObject {
        val chat = own ?: return kept(key)
        return kept(listOf(chat, "$key.before", key).firstOrNull(m.prefs::contains) ?: key)
    }

    fun choose(vararg entries: Pair<String, Any?>) {
        val next = pick.with(*entries)
        val editor = m.prefs.edit()
        if (!m.prefs.contains("$key.before")) editor.putString("$key.before", kept(key).toString())
        editor.putString(key, next.toString())
        own?.let { editor.putString(it, next.toString()) }
        editor.apply()
        pick = next
        for (other in m.talks.values) if (other.key == key) other.pick = other.picked()
    }

    private fun settlePick() {
        own?.let { m.prefs.edit().putString(it, pick.toString()).apply() }
    }

    suspend fun ready() {
        if (form == null && !running) read()
    }

    var once by mutableStateOf<JSONObject?>(null)
        private set
    val limited get() = once != null || allowances.any { (name, _) -> allowed(name) != (name in usual) }

    fun allowed(name: String) = (once ?: pick.obj("allow")).optBoolean(name, name in usual)

    fun once(on: Boolean) {
        once = if (on) JSONObject(pick.obj("allow").toString()) else null
    }

    fun allow(name: String, on: Boolean) {
        val next = JSONObject((once ?: pick.obj("allow")).toString()).put(name, on)
        if (once != null) once = next else choose("allow" to next)
    }

    val seat = Seat(m, this)
    fun served() = seat.served()

    private fun ask() = screen("talk", "bot" to bot, "id" to id.ifEmpty { null }, "workspace" to workspace.ifEmpty { null }, "routine" to routine.ifEmpty { null })

    fun open(chat: String, space: String = "") {
        if (running) return
        id = chat
        workspace = space
        routine = ""
        fresh = chat.isEmpty()
        always = emptySet()
        fault = ""
        output = ""
        usage = ""
        opened.clear()
        form = null
        load()
    }

    fun load() {
        if (running || routine.isNotEmpty()) return
        m.scope.launch {
            try { read() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message.orEmpty() }
        }
    }

    private suspend fun read() {
        if (id.isEmpty() && !fresh && routine.isEmpty()) {
            val last = m.read(screen("chats", "q" to "")).rows("rows").firstOrNull { it.obj("bot").text("id") == bot }
            id = last?.text("id").orEmpty()
        }
        val next = m.read(ask())
        id = next.text("id")
        form = next
        if (!running) pick = picked()
    }

    fun run(routine: String, workspace: String) {
        if (running) return
        id = ""
        this.workspace = workspace
        this.routine = routine
        pick = kept(key)
        always = emptySet()
        fault = ""
        usage = ""
        form = null
        start { form!!.obj("values").text("message") }
    }

    fun send(text: String) {
        val links = about.joinToString(" ") { "[${it.text("title")}](${it.text("url")})" }
        val message = listOf(links, text.trim()).filter { it.isNotEmpty() }.joinToString("\n")
        if (message.isEmpty() || running || pending != null) return
        m.drafts[draft] = ""
        val kept = about.toList()
        about.clear()
        sent = message
        val target = m.profile
        start({
            if (target != m.profile || m.locked) {
                try { m.drafts.restore(target, draft, message) } catch (_: Exception) { m.fail("書きかけの文を残せませんでした") }
            } else {
                about.addAll(kept)
                if (m.drafts[draft].isEmpty()) m.drafts[draft] = text
            }
        }) { message }
    }

    private fun start(lost: () -> Unit = {}, message: () -> String) {
        val target = m.profile
        val turn = ++round
        running = true
        since = System.currentTimeMillis()
        fault = ""
        output = ""
        steps = emptyList()
        asks = null
        job = m.scope.launch {
            var done = false
            var watcher: Job? = null
            try {
                read()
                sent = message()
                val original = checkNotNull(form)
                val mirrored = m.mirrored
                val own = if (mirrored) emptyMap() else {
                    val served = served()
                    val config = served.config ?: error("${served.name} の接続を設定してください")
                    fields(served, config) + allowances.associate { (name, _) -> name to allowed(name).toString() }
                }
                val values = original.map("values") + own + ("message" to sent) + (if (pc.isEmpty()) emptyMap() else mapOf("pcSecret" to m.pcSecret()))
                if (mirrored || pc.isNotEmpty()) watcher = m.scope.launch { watch(id) }
                val next = m.send(native("ask", "original" to original, "values" to values), target)
                done = true
                if (target != m.profile) return@launch
                routine = ""
                read()
                settlePick()
                usage = next.text("acpUsage")
                sent = ""
                val asked = pending
                if (!mirrored && asked != null && (!asked.optBoolean("confirm") || asked.text("name") in always || m.base.obj("jobs").optBoolean("auto"))) settle(true)
                m.load()
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                fault = failure.message.orEmpty()
                if (!done) lost()
            } finally {
                watcher?.cancel()
                m.remote.ease()
                if (turn == round) {
                    if (done && pending == null) once = null
                    steps = emptyList()
                    asks = null
                    sent = ""
                    running = false
                }
            }
        }
    }

    private suspend fun watch(chat: String) {
        var after = 0L
        while (true) {
            val news = try { m.hear(link("watch", "chat" to chat, "after" to after)) } catch (_: IllegalStateException) { return }
            after = news.getLong("revision")
            if (!news.optBoolean("running")) continue
            steps = news.rows("steps")
            asks = news.optJSONObject("asks")
        }
    }

    fun decide(answer: String) {
        val ask = asks?.getLong("id") ?: return
        asks = null
        m.run { m.send(link("decide", "chat" to id, "ask" to ask, "answer" to answer)) }
    }

    fun choosePc(pc: String) = m.run {
        m.send(native("choose_pc", "bot" to bot, "id" to pc))
        for (talk in m.talks.values) if (talk.bot == bot) talk.load()
    }

    fun fields(served: Served, config: Connection): Map<String, String> = buildMap {
        put("endpoint", config.endpoint)
        put("model", served.model)
        put("token", if (config.plan) "" else config.token)
        (if (config.plan) "chatgpt" else config.provider)?.let { put("provider", it) }
        config.cwd?.let { put("cwd", it) }
        if (config.endpoint.startsWith(localAgent)) put("profileModel", config.model)
        if (pick.text("service").isNotEmpty()) put("acpAgent", "profile")
        if (pick.text("service").isNotEmpty() || pick.text("model").isNotEmpty()) put("selectedModel", "true")
        put("effort", served.effort)
        putAll(m.github.values())
    }

    fun stop() {
        if (!running) return
        val asked = sent
        val chat = id
        if (steps.isNotEmpty() || m.mirrored) {
            m.run { m.send(native("stop", "id" to chat)) }
            return
        }
        round++
        job?.cancel()
        m.scope.launch { runCatching { m.send(native("stop", "id" to chat)) } }
        running = false
        sent = ""
        if (m.drafts[draft].isEmpty()) m.drafts[draft] = asked
    }

    fun answer(approve: Boolean, keep: Boolean = false) {
        if (running) return
        if (keep) pending?.let { always = always + it.text("name") }
        val turn = ++round
        running = true
        since = System.currentTimeMillis()
        job = m.scope.launch {
            try { settle(approve) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message.orEmpty() }
            finally {
                if (turn == round) {
                    if (pending == null) once = null
                    running = false
                }
            }
        }
    }

    private suspend fun settle(approve: Boolean) {
        val done = m.send(native("review_proposal", "id" to id, "bot" to bot, "expected" to pending, "approve" to approve, "values" to m.github.values() + ("id" to id)))
        output = done.text("output")
        read()
        if ("\"ticket\"" in output) history.lastOrNull { it.text("kind") == "tools" }?.let { opened.add(it.optInt("at")) }
        m.load()
        for (job in done.rows("jobs")) m.arrange(job.text("id"), job.optBoolean("comment"))
    }
}

fun Mobile.quote(bot: String, text: String) = run {
    window.go(Place("bot", bot))
    val talk = talk(bot)
    talk.page = ""
    talk.ready()
    drafts[talk.draft] = listOf(drafts[talk.draft], text).filter { it.isNotEmpty() }.joinToString("\n") + "\n"
}

fun Mobile.talk(bot: String, window: Window = this.window, chat: String = ""): Talk {
    val own = bot(bot)?.text("id") ?: bot
    val key = "${window.key}.$own"
    val kept = talks[key]
    if (kept?.running == true) return kept
    val wanted = chat.ifEmpty { kept?.id.orEmpty() }
    val found = if (kept != null && wanted.isEmpty()) null else left(own, wanted)
    if (kept != null && found == null) return kept
    return (found ?: Talk(this, own)).also { talks[key] = it }
}

private fun Mobile.left(bot: String, chat: String): Talk? {
    val open = windows.map { "${it.key}.$bot" }
    val at = talks.entries.filter { (at, talk) -> talk.bot == bot && talk.held && at !in open && (chat.isEmpty() || talk.id == chat) }.maxByOrNull { it.value.running }?.key
    return at?.let(talks::remove)
}

fun Mobile.openChat(bot: String, id: String = "", workspace: String = "") {
    val own = bot.ifEmpty { base.text("mainBotId") }
    val talk = talk(own, chat = id)
    talk.page = ""
    if (id.isEmpty() || talk.id != id) talk.open(id, workspace)
    window.go(Place("bot", own))
}

fun Mobile.runRoutine(bot: String, routine: String, workspace: String) {
    val own = bot(bot)?.text("id") ?: bot
    val talk = talks.getOrPut("${window.key}.$own") { Talk(this, own) }
    talk.page = ""
    talk.run(routine, workspace)
    layers.clear()
    window.go(Place("bot", own))
}

fun Mobile.askAbout(task: JSONObject) {
    val own = base.text("mainBotId")
    openChat(own)
    talk(own).about.apply {
        clear()
        add(json("title" to task.text("title"), "url" to task.text("url")))
    }
}

fun Mobile.deleteChat(row: JSONObject) = layers.confirm("会話を消す", "「${row.text("title")}」を消します。元に戻せません。", "消す") {
    run {
        val id = row.text("id")
        val bot = row.obj("bot").text("id")
        send(native("delete_chat", "id" to id, "bot" to bot, "updated" to row.getLong("updated")))
        for (talk in talks.values) if (talk.id == id) talk.open("")
        load()
    }
}
