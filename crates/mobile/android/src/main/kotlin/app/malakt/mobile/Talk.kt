package app.malakt.mobile

import android.net.Uri
import androidx.compose.runtime.derivedStateOf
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

class Held(val name: String) {
    var part by mutableStateOf<JSONObject?>(null)
}

class Later(val text: String, val files: List<JSONObject> = emptyList()) {
    val mark = UUID.randomUUID().toString()
    var taken = false
}

class Rewrite(val of: Branch, val text: String)

data class Branch(val chat: String, val at: Int, val seat: String = "") {
    val key get() = "$chat/${seat.ifEmpty { "$at" }}"
    fun same(other: Branch?) = other != null && chat == other.chat && if (seat.isEmpty() || other.seat.isEmpty()) at == other.at else seat == other.seat
}

class Talk(private val m: Mobile, val bot: String, from: Branch? = null) {
    var thread by mutableStateOf(from)
        private set
    var branch by mutableStateOf<Branch?>(null)
    val busy get() = (steps + rows.flatMap { it.rows("steps") }).any { it.text("s") == "running" }
    var id by mutableStateOf("")
        private set
    var form by mutableStateOf<JSONObject?>(null)
        private set
    var page by mutableStateOf("")
    var running by mutableStateOf(false)
        private set
    var replied by mutableStateOf(false)
        private set
    val working get() = running && !replied
    var since by mutableLongStateOf(0L)
        private set
    var sent by mutableStateOf("")
        private set
    var fault by mutableStateOf("")
    var writing by mutableStateOf("")
    var doing by mutableStateOf("")
        private set
    var steps by mutableStateOf(emptyList<JSONObject>())
        private set
    var asks by mutableStateOf<JSONObject?>(null)
        private set
    val asker get() = if (asks != null) this else m.talks.values.firstOrNull { id.isNotEmpty() && it.thread?.chat == id && it.asks != null }
    private var going = false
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
    var editing by mutableStateOf<Branch?>(null)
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
    private var fresh = false
    private var job: Job? = null
    private var hearing: Job? = null
    private var round = 0
    private var after: (() -> Unit)? = null
    private val home = m.profile
    var insists by mutableStateOf(false)
        private set
    private val owns get() = !form?.rows("history").isNullOrEmpty()
    var pick by mutableStateOf(m.botPick(bot))
        private set

    val held get() = running || fault.isNotEmpty()
    val gone get() = form?.optBoolean("gone") == true

    fun face(bot: JSONObject) = form?.takeIf { gone }?.optJSONObject("face") ?: bot

    val draft get() = thread?.let { "chat:${it.key}" } ?: if (form?.rows("history").isNullOrEmpty()) "chat:$bot" else "chat:$id"
    val stamp get() = form?.text("stamp").orEmpty()
    val history get() = form?.rows("rows").orEmpty()

    fun of(row: JSONObject) = Branch(id, row.optInt("at", -1), row.text("seat"))

    fun branchAt(at: Int) = history.firstOrNull { it.text("kind") in listOf("me", "bot") && it.optInt("at", -1) == at }?.let(this::of) ?: Branch(id, at)

    private fun picked() = form?.takeIf { owns }?.optJSONObject("ai") ?: m.botPick(bot)

    private val asked get() = if (served().kept) pick else JSONObject()

    fun choose(vararg entries: Pair<String, Any?>) {
        val before = asked
        insists = true
        pick = before.with(*entries)
        val served = served()
        pick = pick.with("service" to served.id, "model" to served.model, "effort" to pick.text("effort"))
        if (owns) form = form?.with("ai" to pick)
        m.choosePick(bot, id, pick)
        for (other in m.talks.values) if (other !== this && other.bot == bot && !other.owns) other.pick = pick
    }

    fun repick() {
        if (form == null) pick = picked() else load()
    }

    private var minds = emptyList<JSONObject>()
    val waits get() = minds.isNotEmpty()

    suspend fun ready() {
        if (form == null && !running) read()
    }

    val placed = derivedStateOf { m.placed(this) }
    val seat = Seat(m, this)
    val usage = Usage(m, this)
    fun served() = seat.served()

    private fun ask() = screen("talk", "bot" to bot, "id" to id.ifEmpty { null }, "workspace" to workspace.ifEmpty { null }, "routine" to routine.ifEmpty { null }, "thread" to thread?.let { json("chat" to it.chat, "at" to it.at, "seat" to it.seat) })

    fun open(chat: String, space: String = "") {
        if (running) return
        turn++
        insists = false
        id = chat
        workspace = space
        routine = ""
        fresh = chat.isEmpty()
        fault = ""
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
            try {
                read()
                if (form?.optBoolean("live") == true) join()
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = m.why(failure) }
        }
    }

    private fun join() {
        if (!running && home == m.profile) start(follows = true) { "" }
    }

    private var turn = 0

    var recall = ""

    private suspend fun read() {
        val turn = turn
        if (id.isEmpty() && !fresh && routine.isEmpty() && thread == null) {
            val mine = m.read(screen("chats", "q" to "")).rows("rows").filter { it.obj("bot").text("id") == bot }
            if (turn != this.turn) return
            id = (mine.firstOrNull { it.text("id") == recall } ?: mine.firstOrNull())?.text("id").orEmpty()
        }
        val next = m.read(ask(), form)
        if (turn != this.turn) return
        val from = shelf
        val typed = draft
        thread = thread?.let { old -> next.obj("thread").let { Branch(old.chat, it.optInt("at", old.at), old.seat.ifEmpty { it.text("seat") }) } }
        if (thread != null) m.drafts.move(typed, draft)
        else for (row in next.rows("rows")) {
            if (row.text("kind") !in listOf("me", "bot") || row.text("seat").isEmpty()) continue
            val of = Branch(next.text("id"), row.optInt("at", -1), row.text("seat"))
            m.drafts.move("chat:${of.chat}/${of.at}", "chat:${of.key}")
        }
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
        sent = ""
        sentFiles = emptyList()
        if (shelf != from) shelves.remove(from)?.let { put(it.toList(), true) }
    }

    fun react(of: Branch, emoji: String) {
        if (!m.writes) return
        val chat = id
        val target = m.profile
        flip(of, emoji)
        m.run {
            try { m.send(native("react", "id" to chat, "bot" to bot, "at" to of.at, "seat" to of.seat, "emoji" to emoji), target) }
            catch (failure: Exception) {
                if (chat == id) flip(of, emoji)
                throw failure
            }
            if (chat == id && target == m.profile && !running) {
                read()
                hear()
            }
        }
    }

    private fun flip(of: Branch, emoji: String) {
        val now = form ?: return
        val name = m.bot(bot)?.text("name").orEmpty()
        form = now.with("rows" to history.map { row ->
            if (row.text("kind") !in listOf("me", "bot") || !of.same(this.of(row))) return@map row
            val chips = row.rows("reactions").toMutableList()
            val found = chips.indexOfFirst { it.text("emoji") == emoji }
            val chip = chips.getOrNull(found)
            when {
                chip == null -> chips.add(json("emoji" to emoji, "mine" to true, "both" to false, "who" to tr("あなた")))
                chip.optBoolean("mine") && !chip.optBoolean("both") -> chips.removeAt(found)
                else -> {
                    val mine = !chip.optBoolean("mine")
                    chips[found] = chip.with("mine" to mine, "both" to mine, "who" to if (mine) tr("あなたと {name}", "name" to name) else name)
                }
            }
            row.with("reactions" to chips)
        })
    }

    fun rewrite(of: Branch, text: String) {
        editing = null
        val said = text.trim()
        val old = history.firstOrNull { it.text("kind") == "me" && of.same(this.of(it)) }?.text("text")
        if (!m.writes || old == null || said.isEmpty() || said == old) return
        edits.removeAll { it.of.same(of) }
        val edit = Rewrite(of, said)
        edits.add(edit)
        rewritten(edit)
        if (!running) sendEdit()
    }

    private fun rewritten(edit: Rewrite) {
        val now = form ?: return
        form = now.with("rows" to history.map { row ->
            if (row.text("kind") != "me" || !edit.of.same(of(row))) row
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
            if (chat == id && target == m.profile && !m.locked && !running && served().config != null) start(hears = true) { "" }
        }
    }

    fun again() {
        if (running || !m.writes) return
        sent = ""
        start(again = true) { "" }
    }

    fun run(routine: String, workspace: String) {
        if (running) return
        turn++
        id = ""
        this.workspace = workspace
        this.routine = routine
        insists = false
        pick = m.botPick(bot)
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
                (m.talks.values + this@Talk).forEach { it.drop(held) }
                m.fail(m.why(failure))
            }
        }
    }

    fun handFiles(next: Talk) {
        val held = files.toList()
        shelves.remove(shelf)
        if (held.isNotEmpty()) next.put(held)
    }

    private fun hold(parts: List<JSONObject>) = put(parts.map { part -> Held(part.text("name")).also { it.part = part } })

    fun send(text: String) {
        if (files.any { it.part == null }) return
        deliver(text, files.mapNotNull { it.part }.also { shelves.remove(shelf) })
        m.tutorialSent()
    }

    fun request(text: String) {
        val typed = m.drafts[draft]
        val held = about
        about = emptyList()
        deliver(text, emptyList())
        m.drafts[draft] = typed
        about = held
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
        if (running) {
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
                try { m.drafts.restore(target, draft, message) } catch (_: Exception) { m.fail(tr("書きかけの文を残せませんでした")) }
            } else {
                about = (about + kept).distinctBy { it.text("url") }
                putBack(listOf(text))
                hold(parts)
            }
        }, files = parts) { message }
    }

    fun pick(option: String) {
        if (running) return
        sent = option
        start { option }
    }

    private fun putBack(texts: List<String>) {
        m.drafts[draft] = (texts + m.drafts[draft]).filter { it.isNotEmpty() }.joinToString("\n")
    }

    private fun giveBack(target: String) {
        val waiting = later.filter { !it.taken }
        val left = waiting.map { it.text }
        later.clear()
        if (left.isEmpty()) return
        hold(waiting.flatMap { it.files })
        if (target != m.profile || m.locked) {
            try { m.drafts.restore(target, draft, left.joinToString("\n")) } catch (_: Exception) { m.fail(tr("書きかけの文を残せませんでした")) }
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
                        val said = m.send(native("steer", "id" to id, "text" to next.text, "mark" to next.mark, "files" to next.files), target)
                        if (!said.optBoolean("taken")) break
                        next.taken = true
                        if (!said.optBoolean("shown", true)) later.remove(next)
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
        if (fault.isNotEmpty() || target != m.profile || m.locked) giveBack(target) else if (edits.isNotEmpty()) sendEdit() else sendNext()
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
        val ask = native("waiting", "id" to id, "at" to row.opt("at"), "text" to row.text("text"), "mark" to row.text("mark"), "act" to act, "said" to row.optJSONObject("wait")?.opt("said"))
        m.run { m.send(ask) }
    }

    private fun follow(apart: List<Int>) {
        if (home != m.profile) return
        for (at in apart) {
            val branch = branchAt(at)
            val talk = m.thread(this, branch, m.window)
            if (talk.running) continue
            talk.after = { if (id == branch.chat && !running) load() }
            talk.join()
        }
    }

    private fun start(lost: () -> Unit = {}, hears: Boolean = false, follows: Boolean = false, edit: Rewrite? = null, files: List<JSONObject> = emptyList(), again: Boolean = false, message: () -> String) {
        val target = m.profile
        val turn = ++round
        running = true
        replied = false
        since = System.currentTimeMillis()
        fault = ""
        steps = emptyList()
        asks = null
        reacted = emptyList()
        writing = ""
        doing = ""
        rows = emptyList()
        going = false
        job = m.scope.launch {
            var done = false
            var watcher: Job? = null
            try {
                read()
                sent = message()
                val original = checkNotNull(form).let {
                    if (hears) it.with("hears" to true) else if (follows) it.with("follow" to true) else if (edit != null) it.with("edit" to json("at" to edit.of.at, "seat" to edit.of.seat, "text" to edit.text)) else it
                }.let { if (again) it.with("again" to true) else it }.with("files" to files)
                watcher = m.scope.launch { watch(id) }
                val news = ask(original, target)
                watcher.cancel()
                done = true
                edits.remove(edit)
                if (target != m.profile) return@launch
                routine = ""
                val typed = draft
                read()
                replied = true
                carry(typed)
                sent = ""
                sentFiles = emptyList()
                reacted = emptyList()
                writing = ""
                doing = ""
                rows = emptyList()
                m.load()
                took(news)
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
                    doing = ""
                    rows = emptyList()
                    sent = ""
                    sentFiles = emptyList()
                    reacted = emptyList()
                    running = false
                    replied = false
                    settled(target)
                    after?.invoke()
                    after = null
                    if (done && fault.isEmpty() && !m.locked && form?.optBoolean("live") == true) join()
                }
            }
        }
    }

    private fun asking(): Map<String, String> {
        val served = served()
        return fields(served, served.config ?: error(tr("{name} の接続を設定してください", "name" to served.name)))
    }

    private suspend fun ask(original: JSONObject, target: String): JSONObject {
        val own = if (m.mirrored) emptyMap() else {
            asking() + listOf("include", "policy").associateWith { "true" } + ("bots" to m.ownChoices().toString()) + ("openaiKey" to m.openaiKey())
        }
        val values = original.map("values") + own + ("message" to (original.optJSONObject("edit")?.text("text") ?: sent)) + (if (pc.isEmpty()) emptyMap() else mapOf("pcSecret" to m.pcSecret()))
        val news = m.send(native("ask", "original" to original, "values" to values), target)
        if (!m.mirrored) news.optJSONObject("github")?.let { m.github.keep(it, target) }
        return news
    }

    private suspend fun watch(chat: String) {
        var after = 0L
        while (true) {
            val news = try { m.hear(link("watch", "chat" to chat, "after" to after)) } catch (_: IllegalStateException) { return }
            after = news.getLong("revision")
            if (!news.optBoolean("running")) continue
            going = true
            news.optLong("since").takeIf { it > 0 }?.let { since = it }
            follow(news.optJSONArray("apart")?.let { list -> List(list.length(), list::getInt) }.orEmpty())
            rows = news.rows("rows")
            val shown = rows.map { it.text("mark") }
            later.removeAll { it.mark in shown }
            steps = news.rows("steps")
            asks = news.optJSONObject("asks")
            reacted = news.strings("reacted")
            writing = news.text("text")
            doing = news.text("doing")
            if (home == m.profile) show(news.rows("goes"))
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
        if (asked.text("service").isNotEmpty() || asked.text("model").isNotEmpty()) put("selectedModel", "true")
        put("effort", served.effort)
        putAll(m.github.values())
    }

    fun stop() {
        if (!running) return
        val asked = sent
        val parts = sentFiles
        val chat = id
        if (m.mirrored || steps.isNotEmpty() || rows.isNotEmpty() || going && routine.isEmpty()) {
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
        doing = ""
        if (edits.isNotEmpty()) {
            edits.clear()
            load()
        }
        putBack(listOf(asked))
        hold(parts)
        sit()
        giveBack(m.profile)
    }

    private fun home() = m.windows.firstOrNull { window -> m.talks.any { (key, talk) -> talk === this && key.startsWith("${window.key}.") } }

    private suspend fun show(goes: List<JSONObject>) {
        if (goes.none { it.optLong("n") > (m.shownMoves[id] ?: 0) }) return
        try { m.load() } catch (_: IllegalStateException) {}
        if (home == m.profile) move(goes)
    }

    private fun move(goes: List<JSONObject>) {
        for (to in goes) {
            val turn = to.optLong("n")
            if (turn > 0) {
                if (turn <= (m.shownMoves[id] ?: 0)) continue
                m.shownMoves[id] = turn
            }
            if (to.text("go") == "mind") minds = minds + to else home()?.let { m.wish(to, it) }
        }
    }

    private fun took(news: JSONObject) {
        move(news.rows("goes"))
        for (job in news.rows("jobs")) m.arrange(job.text("id"), job.optBoolean("comment"))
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
    val made = found ?: Talk(this, own)
    if (found == null && !fresh) made.recall = window.chats[own].orEmpty()
    talks[key] = made
    return made
}

private fun Mobile.left(bot: String, chat: String): Talk? {
    val open = windows.map { "${it.key}.$bot" }
    val at = talks.entries.filter { (at, talk) -> talk.bot == bot && talk.thread == null && talk.held && at !in open && (chat.isEmpty() || talk.id == chat) }.maxByOrNull { it.value.running }?.key
    return at?.let(talks::remove)
}

fun Mobile.thread(talk: Talk, of: Branch, window: Window): Talk {
    val room = "${window.key}.${talk.bot}/"
    talks.entries.firstOrNull { it.key.startsWith(room) && of.same(it.value.thread) }?.let { return it.value }
    return talks.getOrPut(room + of.key) { talks.values.firstOrNull { of.same(it.thread) && it.running } ?: Talk(this, talk.bot, of) }
}

private fun Mobile.setAside(bot: String, window: Window = this.window) {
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

fun Mobile.askBot(text: String) {
    val own = base.text("mainBotId")
    layers.clear()
    openChat(own)
    talk(own).request(text)
}

fun Mobile.chooseBot(talk: Talk, bot: String) {
    val chat = talk.thread?.chat ?: talk.id
    run {
        send(native("choose_bot", "id" to chat, "bot" to bot))
        val left = talks.filterValues { it.thread == null && it.id == chat && it.bot != bot }
        talks.values.filter { (it.id == chat || it.thread?.chat == chat) && it !in left.values }.forEach { it.load() }
        val here = window
        val seated = left.entries.groupBy({ (key, _) -> (windows.firstOrNull { key.startsWith("${it.key}.") } ?: here).key }, { it.value })
        for (one in listOf(here) + (windows - here)) {
            val olds = seated[one.key] ?: continue
            val shown = one === here || one.place.kind == "bot" && olds.any { it.bot == (bot(one.place.id)?.text("id") ?: one.place.id) }
            if (talks["${one.key}.$bot"].let { it != null && it.id != chat }) {
                if (!shown) {
                    val next = talks.values.firstOrNull { it.thread == null && it.id == chat && it.bot == bot }
                    for (old in olds) {
                        next?.let(old::handFiles)
                        old.open("")
                    }
                    continue
                }
                setAside(bot, one)
            }
            val next = this@chooseBot.talk(bot, one, chat)
            if (next.id != chat) next.open(chat)
            for (old in olds) {
                old.handFiles(next)
                old.open("")
            }
            if (shown) {
                next.page = ""
                one.go(Place("bot", bot))
            }
        }
        load()
    }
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

fun Mobile.deleteChat(row: JSONObject) = layers.confirm(tr("会話を消す"), tr("「{title}」を消します。元に戻せません。", "title" to row.text("title")), tr("消す", "chat")) {
    run {
        val id = row.text("id")
        val bot = row.obj("bot").text("id")
        send(native("delete_chat", "id" to id, "bot" to bot, "updated" to row.getLong("updated")))
        for (talk in talks.values) if (talk.id == id) talk.open("")
        load()
    }
}
