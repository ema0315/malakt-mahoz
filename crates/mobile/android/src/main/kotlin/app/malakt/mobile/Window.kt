package app.malakt.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.util.UUID
import org.json.JSONObject

data class Place(val kind: String = "home", val id: String = "", val chat: String = "") {
    val tabbed get() = kind == "terminal" || kind == "browser"
    val page get() = if (tabbed) Place("terminal") else this

    fun json() = json("kind" to kind, "id" to id, "chat" to chat)
}

fun JSONObject.place() = Place(text("kind").ifEmpty { "home" }, text("id"), text("chat"))

private val pages = mapOf("タイマー" to "timer", "ポモドーロ" to "pomodoro", "ターミナル" to "terminal", "ブラウザ" to "browser")

private val local = setOf("open", "limit", "quick")

class Window(place: Place = Place()) {
    val key: String = UUID.randomUUID().toString()
    var place by mutableStateOf(place)
        private set
    var back by mutableStateOf(emptyList<Place>())
        private set
    var ahead by mutableStateOf(emptyList<Place>())
        private set
    var task by mutableStateOf("")
    var comment by mutableStateOf("")
    var menu by mutableStateOf(false)
    var mine by mutableStateOf(false)
    private val titles = mutableStateMapOf<Place, String>()
    val title get() = titles[place].orEmpty()
    var name by mutableStateOf("")
    private var seen = ""
    val chats = mutableMapOf<String, String>()
    val lists = mutableStateMapOf<String, JSONObject>()
    val picked = mutableStateListOf<String>()
    val folded = mutableStateListOf<String>()
    val terminal = Terminal()
    private val modes = mutableStateMapOf<String, Compose>()
    var focused by mutableStateOf("")

    init {
        if (place.tabbed) terminal.wants(place.kind)
    }

    fun entitle(place: Place, title: String) {
        titles[place] = title
    }

    fun composing(task: String) = modes[task] ?: Compose()

    fun compose(task: String, mode: Compose, focus: Boolean = true) {
        modes[task] = mode
        focused = if (focus) task else ""
    }

    fun go(next: Place) {
        menu = false
        task = ""
        if (next == place) return
        back = back + place
        ahead = emptyList()
        shift(next)
    }

    fun swap(next: Place) {
        place = next
    }

    fun leave(gone: Set<String>) {
        val left = { spot: Place -> spot.kind == "list" && spot.id in gone }
        back = back.filterNot(left)
        ahead = ahead.filterNot(left)
        if (left(place)) shift(Place())
    }

    fun move(backward: Boolean): Boolean {
        if (backward) {
            val next = back.lastOrNull() ?: return false
            ahead = ahead + place
            back = back.dropLast(1)
            shift(next)
        } else {
            val next = ahead.lastOrNull() ?: return false
            back = back + place
            ahead = ahead.dropLast(1)
            shift(next)
        }
        return true
    }

    private fun carry(next: Place) {
        if (place.kind == "list") seen = place.id
        if (next.kind != "list" || seen.isEmpty() || seen == next.id) return
        val here = json(*local.filter(query(next.id)::has).map { it to query(next.id).get(it) }.toTypedArray())
        val from = query(seen)
        for (key in from.keys()) if (key !in local) here.put(key, from.get(key))
        lists[next.id] = here
    }

    private fun shift(next: Place) {
        carry(next)
        place = next
        if (next.tabbed) terminal.wants(next.kind)
        picked.clear()
    }

    fun query(scope: String): JSONObject = lists[scope] ?: JSONObject()

    fun ask(scope: String, set: JSONObject) {
        lists[scope] = query(scope).merged(set)
    }

    fun arrange(set: JSONObject, mine: Boolean?) {
        mine?.let { this.mine = it }
        if (set.length() == 0) return go(Place("home"))
        if (place.kind != "list") go(back.lastOrNull { it.kind == "list" } ?: Place("list", "all"))
        task = ""
        ask(place.id, set)
    }

    fun record() = json(
        "name" to name, "place" to place.json(), "task" to task,
        "back" to back.map { it.json() }, "ahead" to ahead.map { it.json() }, "lists" to lists.toMap(), "chats" to chats.toMap(),
    )

    private fun earlier(record: JSONObject) = apply {
        val space = record.text("workspace").ifEmpty { "all" }
        val spot = { row: JSONObject ->
            when (row.text("tab")) {
                "tasks" -> Place("list", space)
                "bots" -> Place("bot", record.text("bot"), record.text("chat"))
                "more" -> Place(pages[row.text("page")] ?: "home")
                else -> Place()
            }
        }
        name = record.text("name")
        place = spot(record.obj("current"))
        back = record.rows("back").map(spot)
        ahead = record.rows("ahead").map(spot)
        val tab = mapOf("open" to "open", "home" to "open", "finished" to "closed")[record.text("filter")]
        val sort = listOf("due", "priority", "new").indexOf(record.text("order"))
        val kept = json("q" to record.text("query").ifEmpty { null }, "tab" to tab, "sort" to sort.takeIf { it > 0 })
        for (key in kept.keys().asSequence().toList()) if (kept.isNull(key)) kept.remove(key)
        if (kept.length() > 0) lists[space] = kept
        if (place.tabbed) terminal.turn(place.kind)
    }

    fun restore(record: JSONObject): Window = if (record.has("current")) earlier(record) else apply {
        name = record.text("name")
        place = record.obj("place").place()
        task = record.text("task")
        back = record.rows("back").map { it.place() }
        ahead = record.rows("ahead").map { it.place() }
        val saved = record.obj("lists")
        for (scope in saved.keys()) lists[scope] = saved.getJSONObject(scope)
        val kept = record.obj("chats")
        for (bot in kept.keys()) chats[bot] = kept.getString(bot)
        if (place.tabbed) terminal.turn(place.kind)
    }

    fun copied() = Window().restore(JSONObject(record().toString())).also { it.chats.clear() }
}
