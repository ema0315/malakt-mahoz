package app.malakt.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.util.UUID
import org.json.JSONObject

data class Place(val kind: String = "home", val id: String = "", val chat: String = "") {
    fun json() = json("kind" to kind, "id" to id, "chat" to chat)
}

fun JSONObject.place() = Place(text("kind").ifEmpty { "home" }, text("id"), text("chat"))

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
    var title by mutableStateOf("")
    val lists = mutableStateMapOf<String, JSONObject>()
    val picked = mutableStateListOf<String>()
    val folded = mutableStateListOf<String>()
    val terminal = Terminal()
    private val modes = mutableStateMapOf<String, Compose>()
    var focused by mutableStateOf("")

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

    private fun shift(next: Place) {
        place = next
        title = ""
        picked.clear()
    }

    fun query(scope: String): JSONObject = lists[scope] ?: JSONObject()

    fun ask(scope: String, set: JSONObject) {
        lists[scope] = query(scope).merged(set)
    }

    fun record() = json(
        "place" to place.json(), "task" to task,
        "back" to back.map { it.json() }, "ahead" to ahead.map { it.json() }, "lists" to lists.toMap(),
    )

    fun restore(record: JSONObject) = apply {
        place = record.obj("place").place()
        task = record.text("task")
        back = record.rows("back").map { it.place() }
        ahead = record.rows("ahead").map { it.place() }
        val saved = record.obj("lists")
        for (scope in saved.keys()) lists[scope] = saved.getJSONObject(scope)
    }

    fun copied() = Window().restore(JSONObject(record().toString()))
}
