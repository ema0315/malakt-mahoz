package app.malakt.mobile

import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.util.UUID

val efforts = listOf("default" to "標準", "low" to "low", "medium" to "medium", "high" to "high", "xhigh" to "xhigh", "max" to "max")

class Held(val name: String) {
    var part by mutableStateOf<JSONObject?>(null)
}

class Later(val text: String, val files: List<JSONObject> = emptyList()) {
    val mark = UUID.randomUUID().toString()
    var taken = false
}

class Rewrite(val at: Int, val text: String)

data class Branch(val chat: String, val at: Int)

class Talk(private val m: Mobile, val bot: String, val thread: Branch? = null) {
    var branch by mutableStateOf<Int?>(null)
    val busy get() = (steps + rows.flatMap { it.rows("steps") }).any { it.text("state") == "running" }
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
    var writing by mutableStateOf("")
    var steps by mutableStateOf(emptyList<JSONObject>())
        private set
    var asks by mutableStateOf<JSONObject?>(null)
        private set
    var rows by mutableStateOf(emptyList<JSONObject>())
        private set
    val later = mutableStateListOf<Later>()
    private var offering = false
    private val shelves = mutableStateMapOf<String, SnapshotStateList<Held>>()
    private val none = mutableStateListOf<Held>()
    val files: List<Held> get() = shelves[shelf] ?: none
    private val shelf get() = if (form == null && thread == null) "chat:$id" else draft
    var sentFiles by mutableStateOf(emptyList<JSONObject>())
        private set
    var editing by mutableStateOf<Int?>(null)
    private val edits = mutableListOf<Rewrite>()
    var reacted by mutableStateOf(emptyList<String>())
        private set
    val pc get() = form?.obj("values")?.text("pc").orEmpty()
    var about: List<JSONObject>
        get() = m.drafts.about(draft)
        set(links) = m.drafts.hold(draft, links)
    val opened = mutableStateListOf<Int>()
    private var workspace = ""
    var routine = ""
        private set
    private var always = emptySet<String>()
    private var fresh = false
    private var made = emptyList<String>()
    private var job: Job? = null
    private var hearing: Job? = null
    private var round = 0
    private var after: (() -> Unit)? = null
    private val home = m.profile
    private val missed = mutableListOf<JSONObject>()
    private val key = "talk.$home.$bot"
    private val own get() = "$key.$id".takeIf { !form?.rows("history").isNullOrEmpty() }
    var pick by mutableStateOf(kept(key))
        private set

    val held get() = running || fault.isNotEmpty()
    val draft get() = if (thread != null) "chat:${thread.chat}/${thread.at}" else if (form?.rows("history").isNullOrEmpty()) "chat:$bot" else "chat:$id"
    val stamp get() = form?.text("stamp").orEmpty()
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

    private var minds = emptyList<JSONObject>()
    private var lent: Map<String, String>? = null
    val waits get() = minds.isNotEmpty()

    private fun settlePick() {
        own?.let { m.prefs.edit().putString(it, pick.toString()).apply() }
    }

    suspend fun ready() {
        if (form == null && !running) read()
    }

    val seat = Seat(m, this)
    val usage = Usage(m, this)
    fun served() = seat.served()

    private fun ask() = screen("talk", "bot" to bot, "id" to id.ifEmpty { null }, "workspace" to workspace.ifEmpty { null }, "routine" to routine.ifEmpty { null }, "thread" to thread?.let { json("chat" to it.chat, "at" to it.at) })

    fun open(chat: String, space: String = "") {
        if (running) return
        turn++
        id = chat
        workspace = space
        routine = ""
        fresh = chat.isEmpty()
        made = emptyList()
        always = emptySet()
        fault = ""
        output = ""
        opened.clear()
        editing = null
        edits.clear()
        branch = null
        form = null
        load()
    }

    fun load() {
        if (running || routine.isNotEmpty()) return
        m.scope.launch {
            try { read() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = m.why(failure) }
        }
    }

    private var turn = 0

    private suspend fun read() {
        val turn = turn
        if (id.isEmpty() && !fresh && routine.isEmpty() && thread == null) {
            val last = m.read(screen("chats", "q" to "")).rows("rows").firstOrNull { it.obj("bot").text("id") == bot }
            if (turn != this.turn) return
            id = last?.text("id").orEmpty()
        }
        val next = m.read(ask())
        if (turn != this.turn) return
        val from = shelf
        id = next.text("id")
        form = next
        if (shelf != from) shelves.remove(from)?.let { put(it.toList(), true) }
        edits.forEach(::rewritten)
        if (!running) pick = picked()
        m.askMind(m.mindKey(bot, id))
    }

    fun forget() {
        if (held || waits || thread != null || editing != null || edits.isNotEmpty() || later.isNotEmpty() || routine.isNotEmpty()) return
        if (form?.rows("history").isNullOrEmpty()) return
        turn++
        hearing?.cancel()
        val from = shelf
        form = null
        rows = emptyList()
        steps = emptyList()
        output = ""
        sent = ""
        sentFiles = emptyList()
        if (shelf != from) shelves.remove(from)?.let { put(it.toList(), true) }
    }

    fun react(at: Int, emoji: String) {
        if (!m.writes) return
        val chat = id
        val target = m.profile
        flip(at, emoji)
        m.run {
            try { m.send(native("react", "id" to chat, "bot" to bot, "at" to at, "emoji" to emoji), target) }
            catch (failure: Exception) {
                if (chat == id) flip(at, emoji)
                throw failure
            }
            if (chat == id && target == m.profile && !running) {
                read()
                hear()
            }
        }
    }

    private fun flip(at: Int, emoji: String) {
        val now = form ?: return
        val name = m.bot(bot)?.text("name").orEmpty()
        form = now.with("rows" to history.map { row ->
            if (row.text("kind") !in listOf("me", "bot") || row.optInt("at", -1) != at) return@map row
            val chips = row.rows("reactions").toMutableList()
            val found = chips.indexOfFirst { it.text("emoji") == emoji }
            val chip = chips.getOrNull(found)
            when {
                chip == null -> chips.add(json("emoji" to emoji, "mine" to true, "both" to false, "who" to "あなた"))
                chip.optBoolean("mine") && !chip.optBoolean("both") -> chips.removeAt(found)
                else -> {
                    val mine = !chip.optBoolean("mine")
                    chips[found] = chip.with("mine" to mine, "both" to mine, "who" to if (mine) "あなたと $name" else name)
                }
            }
            row.with("reactions" to chips)
        })
    }

    fun rewrite(at: Int, text: String) {
        editing = null
        val said = text.trim()
        val old = history.firstOrNull { it.text("kind") == "me" && it.optInt("at", -1) == at }?.text("text")
        if (!m.writes || old == null || said.isEmpty() || said == old) return
        edits.removeAll { it.at == at }
        val edit = Rewrite(at, said)
        edits.add(edit)
        rewritten(edit)
        if (!running && pending == null) sendEdit()
    }

    private fun rewritten(edit: Rewrite) {
        val now = form ?: return
        form = now.with("rows" to history.map { row ->
            if (row.text("kind") != "me" || row.optInt("at", -1) != edit.at) row
            else row.with("text" to edit.text, "prose" to emptyList<Any>(), "edited" to true)
        })
    }

    private fun sendEdit() {
        val edit = edits.first()
        start({
            edits.clear()
            if (!m.locked) load()
        }, edit = edit) { "" }
    }

    private fun hear() {
        hearing?.cancel()
        if (m.mirrored || form?.optBoolean("noted") != true) return
        val chat = id
        val target = m.profile
        hearing = m.scope.launch {
            delay(2000)
            if (chat == id && target == m.profile && !m.locked && !running && pending == null && served().config != null) start(hears = true) { "" }
        }
    }

    fun run(routine: String, workspace: String) {
        if (running) return
        turn++
        id = ""
        this.workspace = workspace
        this.routine = routine
        pick = kept(key)
        always = emptySet()
        fault = ""
        form = null
        start { form!!.obj("values").text("message") }
    }

    private fun put(held: List<Held>, first: Boolean = false) {
        val own = shelves.getOrPut(shelf) { mutableStateListOf() }
        own.addAll(if (first) 0 else own.size, held)
    }

    fun drop(held: Held) = shelves.values.forEach { it.remove(held) }

    fun attach(uris: List<Uri>) {
        val chosen = uris.map { it to Held(it.lastPathSegment.orEmpty().substringAfterLast('/')) }
        put(chosen.map { it.second })
        val target = m.profile
        for ((uri, held) in chosen) m.scope.launch {
            try { held.part = m.staged(uri) { m.send(native("chat_attach", "path" to it.absolutePath), target) } }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                drop(held)
                m.fail(m.why(failure))
            }
        }
    }

    private fun hold(parts: List<JSONObject>) = put(parts.map { part -> Held(part.text("name")).also { it.part = part } })

    fun send(text: String) {
        if (files.any { it.part == null }) return
        deliver(text, files.mapNotNull { it.part }.also { shelves.remove(shelf) })
    }

    fun absorb(text: String) {
        if (listOf("task/", "workspace/", "comment/").none { "malakt-mahoz://$it" in text }) return
        m.run {
            val said = m.read(screen("carried", "text" to text))
            if (m.drafts[draft] != text || said.rows("about").isEmpty()) return@run
            m.drafts[draft] = said.text("rest")
            hold(said)
        }
    }

    fun hold(said: JSONObject) {
        about = (about + said.rows("about")).distinctBy { it.text("url") }
    }

    fun drop(one: JSONObject) {
        about = about.filter { it.text("url") != one.text("url") }
    }

    private fun deliver(text: String, parts: List<JSONObject>) {
        val links = about.joinToString(" ") { "[${it.text("title")}](${it.text("url")})" }
        val message = listOf(links, text.trim()).filter { it.isNotEmpty() }.joinToString("\n")
        if (message.isEmpty() && parts.isEmpty()) return
        m.drafts[draft] = ""
        if (running || pending != null) {
            about = emptyList()
            later.add(Later(message, parts))
            offer()
            return
        }
        val kept = about
        about = emptyList()
        sent = message
        sentFiles = parts
        val target = m.profile
        start({
            if (target != m.profile || m.locked) {
                try { m.drafts.restore(target, draft, message) } catch (_: Exception) { m.fail("書きかけの文を残せませんでした") }
            } else {
                about = (about + kept).distinctBy { it.text("url") }
                putBack(listOf(text))
                hold(parts)
            }
        }, files = parts) { message }
    }

    fun pick(option: String) {
        if (running || pending != null) return
        sent = option
        start { option }
    }

    private fun putBack(texts: List<String>) {
        m.drafts[draft] = (texts + m.drafts[draft]).filter { it.isNotEmpty() }.joinToString("\n")
    }

    private fun giveBack(target: String) {
        val waiting = later.filter { !it.taken }
        val apart = missed.flatMap { it.rows("parallel") }
        val left = waiting.map { it.text } + apart.map { it.text("text") }
        later.clear()
        missed.clear()
        if (left.isEmpty()) return
        hold(waiting.flatMap { it.files } + apart.flatMap { it.rows("files") })
        if (target != m.profile || m.locked) {
            try { m.drafts.restore(target, draft, left.joinToString("\n")) } catch (_: Exception) { m.fail("書きかけの文を残せませんでした") }
        } else putBack(left)
    }

    private fun offer() {
        if (offering || home != m.profile || id.isEmpty() || later.none { !it.taken }) return
        offering = true
        val target = m.profile
        m.scope.launch {
            try {
                while (target == m.profile) {
                    val next = later.firstOrNull { !it.taken } ?: break
                    try {
                        val said = m.send(native("steer", "id" to id, "bot" to bot, "text" to next.text, "mark" to next.mark, "files" to next.files, "routes" to routes()), target)
                        if (!said.optBoolean("taken")) break
                        next.taken = true
                        if (said.optBoolean("kept") && target == m.profile) read()
                        moved(said)
                        if (said.optBoolean("routing")) route(next.mark, target)
                        if (said.optBoolean("kept") || !said.optBoolean("shown", true)) later.remove(next)
                    } catch (cancelled: CancellationException) { throw cancelled }
                    catch (failure: Exception) {
                        if (target == m.profile && !m.locked && later.remove(next)) {
                            putBack(listOf(next.text))
                            hold(next.files)
                            fault = m.why(failure)
                        }
                        break
                    }
                }
            } finally { offering = false }
            if (!running) settled(target)
        }
    }

    private fun sendNext() {
        if (offering) return
        later.removeAll { it.taken }
        if (later.isNotEmpty()) later.removeAt(0).let { deliver(it.text, it.files) }
    }

    fun sit() {
        if (m.locked) return
        for (mind in minds) {
            if (mind.has("provider")) seat.service(mind.text("provider"))
            if (mind.has("model")) seat.model(mind.text("model"))
            if (mind.has("effort")) seat.effort(mind.text("effort"))
        }
        minds = emptyList()
    }

    private fun settled(target: String) {
        if (target == m.profile) sit()
        if (fault.isNotEmpty() || target != m.profile || m.locked) giveBack(target) else if (missed.isNotEmpty()) {
            catchUp()
            settled(target)
        } else if (pending != null) offer() else if (edits.isNotEmpty()) sendEdit() else sendNext()
    }

    private fun carry(from: String) {
        val text = m.drafts[from]
        val links = m.drafts.about(from)
        if (draft == from || (text.isEmpty() && links.isEmpty()) || m.windows.none { m.talks["${it.key}.$bot"] === this }) return
        m.drafts[from] = ""
        m.drafts.hold(from, emptyList())
        about = (links + about).distinctBy { it.text("url") }
        putBack(listOf(text))
    }

    fun waiting(row: JSONObject, act: String) {
        val ask = native("waiting", "id" to id, "at" to row.opt("at"), "text" to row.text("text"), "mark" to row.text("mark"), "act" to act)
        m.run { moved(m.send(ask)) }
    }

    private fun routes() = !m.mirrored && thread == null && served().config?.agent == false

    private fun route(mark: String, target: String) = m.scope.launch {
        try { moved(m.send(native("route", "id" to id, "mark" to mark, "values" to asking()), target)) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { m.fail(m.why(failure)) }
    }

    private fun moved(news: JSONObject) {
        if (home != m.profile) {
            missed.add(news)
            return
        }
        if (m.mirrored) return
        for (one in news.rows("parallel")) {
            val branch = Branch(id, one.getInt("at"))
            m.thread(this, branch.at, m.window).branches(one.text("text"), one.rows("files")) { if (id == branch.chat && !running) load() }
        }
        for (at in news.optJSONArray("back")?.let { list -> List(list.length(), list::getInt) }.orEmpty()) {
            m.talks.values.firstOrNull { it.thread == Branch(id, at) }?.withdraw()
        }
        news.text("why").takeIf { it.isNotEmpty() }?.let(m::fail)
    }

    private fun catchUp() {
        if (home != m.profile || missed.isEmpty()) return
        val news = missed.toList()
        missed.clear()
        news.forEach(::moved)
    }

    private fun branches(text: String, parts: List<JSONObject>, done: () -> Unit) {
        sent = text
        sentFiles = parts
        after = done
        start({
            putBack(listOf(text))
            hold(parts)
        }, files = parts) { text }
    }

    private fun withdraw() {
        if (!running) return
        round++
        job?.cancel()
        val chat = id
        m.scope.launch { runCatching { m.send(native("stop", "id" to chat)) } }
        after = null
        running = false
        sent = ""
        sentFiles = emptyList()
        writing = ""
        sit()
    }

    private fun start(lost: () -> Unit = {}, hears: Boolean = false, edit: Rewrite? = null, files: List<JSONObject> = emptyList(), message: () -> String) {
        val target = m.profile
        val turn = ++round
        running = true
        since = System.currentTimeMillis()
        fault = ""
        output = ""
        made = emptyList()
        steps = emptyList()
        asks = null
        reacted = emptyList()
        writing = ""
        rows = emptyList()
        job = m.scope.launch {
            var done = false
            var watcher: Job? = null
            try {
                read()
                sent = message()
                val original = checkNotNull(form).let {
                    if (hears) it.with("hears" to true) else if (edit != null) it.with("edit" to json("at" to edit.at, "text" to edit.text)) else it
                }.with("files" to files)
                watcher = m.scope.launch { watch(id) }
                ask(original, target)
                watcher.cancel()
                done = true
                edits.remove(edit)
                if (target != m.profile) return@launch
                routine = ""
                val typed = draft
                read()
                carry(typed)
                settlePick()
                sent = ""
                sentFiles = emptyList()
                reacted = emptyList()
                writing = ""
                rows = emptyList()
                if (granted) {
                    settle(true)
                    follow(target)
                }
                m.load()
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                if (turn != round) return@launch
                fault = m.why(failure)
                if (!done) lost()
            } finally {
                watcher?.cancel()
                m.remote.ease()
                if (turn == round) {
                    steps = emptyList()
                    asks = null
                    writing = ""
                    rows = emptyList()
                    sent = ""
                    sentFiles = emptyList()
                    reacted = emptyList()
                    running = false
                    settled(target)
                    after?.invoke()
                    after = null
                }
            }
        }
    }

    private val granted: Boolean
        get() {
            val asked = pending
            return !m.mirrored && asked != null && (!asked.optBoolean("confirm") || asked.text("name") in always || m.base.obj("jobs").optBoolean("auto"))
        }

    private fun asking(): Map<String, String> {
        if (m.locked) lent?.let { return it }
        val served = served()
        return fields(served, served.config ?: error("${served.name} の接続を設定してください"))
    }

    private suspend fun ask(original: JSONObject, target: String) {
        val own = if (m.mirrored) emptyMap() else {
            asking() + listOf("tools", "expanded_read", "propose", "expanded_write", "gh", "include", "policy").associateWith { "true" } + ("bots" to m.ownChoices().toString())
        }
        val values = original.map("values") + own + ("message" to (original.optJSONObject("edit")?.text("text") ?: sent)) + (if (pc.isEmpty()) emptyMap() else mapOf("pcSecret" to m.pcSecret()))
        m.send(native("ask", "original" to original, "values" to values), target)
    }

    private suspend fun follow(target: String) {
        while (!m.mirrored && target == m.profile) {
            val original = checkNotNull(form).with("follow" to made)
            val watcher = m.scope.launch { watch(id) }
            try { ask(original, target) } finally { watcher.cancel() }
            if (target != m.profile) return
            read()
            settlePick()
            steps = emptyList()
            asks = null
            writing = ""
            rows = emptyList()
            if (!granted) return
            settle(true)
        }
    }

    private suspend fun watch(chat: String) {
        var after = 0L
        while (true) {
            val news = try { m.hear(link("watch", "chat" to chat, "after" to after)) } catch (_: IllegalStateException) { return }
            after = news.getLong("revision")
            if (!news.optBoolean("running")) continue
            catchUp()
            rows = news.rows("rows")
            val shown = rows.map { it.text("mark") }
            later.removeAll { it.mark in shown }
            steps = news.rows("steps")
            asks = news.optJSONObject("asks")
            reacted = news.strings("reacted")
            writing = news.text("text")
            offer()
        }
    }

    fun decide(answer: String) {
        val ask = asks?.getLong("id") ?: return
        asks = null
        m.run { m.send(link("decide", "chat" to id, "ask" to ask, "answer" to answer)) }
    }

    fun fields(served: Served, config: Connection): Map<String, String> = buildMap {
        put("endpoint", config.endpoint)
        put("model", served.model)
        put("token", if (config.plan) "" else config.token)
        (if (config.plan) "chatgpt" else config.provider)?.let { put("provider", it) }
        if (config.agent) put("pcSecret", m.pcSecret())
        if (pick.text("service").isNotEmpty() || pick.text("model").isNotEmpty()) put("selectedModel", "true")
        put("effort", served.effort)
        putAll(m.github.values())
    }

    fun stop() {
        if (!running) return
        val asked = sent
        val parts = sentFiles
        val chat = id
        if (steps.isNotEmpty() || rows.isNotEmpty() || m.mirrored) {
            m.run { m.send(native("stop", "id" to chat)) }
            return
        }
        round++
        job?.cancel()
        m.scope.launch { runCatching { m.send(native("stop", "id" to chat)) } }
        running = false
        sent = ""
        sentFiles = emptyList()
        writing = ""
        if (edits.isNotEmpty()) {
            edits.clear()
            load()
        }
        putBack(listOf(asked))
        hold(parts)
        sit()
        giveBack(m.profile)
    }

    fun answer(approve: Boolean, keep: Boolean = false) {
        if (running) return
        if (keep) pending?.let { always = always + it.text("name") }
        val target = m.profile
        val turn = ++round
        running = true
        since = System.currentTimeMillis()
        fault = ""
        rows = emptyList()
        job = m.scope.launch {
            try {
                settle(approve)
                follow(target)
                m.load()
            }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { if (turn == round) fault = m.why(failure) }
            finally {
                m.remote.ease()
                if (turn == round) {
                    steps = emptyList()
                    asks = null
                    writing = ""
                    rows = emptyList()
                    running = false
                    settled(target)
                }
            }
        }
    }

    private fun home() = m.windows.firstOrNull { window -> m.talks.any { (key, talk) -> talk === this && key.startsWith("${window.key}.") } }

    private suspend fun settle(approve: Boolean) {
        if (approve && !m.mirrored && !m.locked) lent = runCatching { asking() }.getOrNull()
        val done = m.send(native("review_proposal", "id" to id, "bot" to bot, "expected" to pending, "approve" to approve, "values" to m.github.values() + ("id" to id)))
        output = done.text("output")
        made = made + output
        read()
        if ("\"ticket\"" in output) history.lastOrNull { it.text("kind") == "tools" }?.let { opened.add(it.optInt("at")) }
        m.load()
        for (to in done.rows("goes")) {
            if (to.text("go") == "mind") minds = minds + to else home()?.let { m.wish(to, it) }
        }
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

fun Mobile.talk(bot: String, window: Window = this.window, chat: String = "", fresh: Boolean = false): Talk {
    val own = bot(bot)?.text("id") ?: bot
    val key = "${window.key}.$own"
    val kept = talks[key]
    if (kept?.running == true) return kept
    val wanted = chat.ifEmpty { kept?.id.orEmpty() }
    val found = if (fresh || kept != null && wanted.isEmpty()) null else left(own, wanted)
    if (kept != null && found == null) return kept
    return (found ?: Talk(this, own)).also { talks[key] = it }
}

private fun Mobile.left(bot: String, chat: String): Talk? {
    val open = windows.map { "${it.key}.$bot" }
    val at = talks.entries.filter { (at, talk) -> talk.bot == bot && talk.thread == null && talk.held && at !in open && (chat.isEmpty() || talk.id == chat) }.maxByOrNull { it.value.running }?.key
    return at?.let(talks::remove)
}

fun Mobile.thread(talk: Talk, at: Int, window: Window): Talk {
    val of = Branch(talk.id, at)
    return talks.getOrPut("${window.key}.${talk.bot}/${of.chat}/$at") { talks.values.firstOrNull { it.thread == of && it.running } ?: Talk(this, talk.bot, of) }
}

private fun Mobile.setAside(bot: String) {
    val key = "${window.key}.${bot(bot)?.text("id") ?: bot}"
    val talk = talks[key]?.takeIf { it.running } ?: return
    talks.remove(key)
    talks["${UUID.randomUUID()}.${talk.bot}"] = talk
}

fun Mobile.startChat(bot: String) {
    setAside(bot)
    talk(bot, fresh = true).open("")
}

fun Mobile.openChat(bot: String, id: String = "", workspace: String = "") {
    val own = bot.ifEmpty { base.text("mainBotId") }
    val now = talks["${window.key}.${bot(own)?.text("id") ?: own}"]
    if (id.isNotEmpty() && now != null && now.id != id) setAside(own)
    val talk = talk(own, chat = id)
    talk.page = ""
    if (id.isEmpty() || talk.id != id) talk.open(id, workspace)
    window.go(Place("bot", own))
}

fun Mobile.runRoutine(bot: String, routine: String, workspace: String) {
    val own = bot(bot)?.text("id") ?: bot
    setAside(own)
    val talk = talks.getOrPut("${window.key}.$own") { Talk(this, own) }
    talk.page = ""
    talk.run(routine, workspace)
    layers.clear()
    window.go(Place("bot", own))
}

fun Mobile.askAbout(task: JSONObject) {
    val own = base.text("mainBotId")
    openChat(own)
    talk(own).about = emptyList()
    carry(task.text("url"), own)
}

fun Mobile.carry(link: String, own: String) {
    val talk = talk(own)
    run { talk.hold(read(screen("carried", "text" to link))) }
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
