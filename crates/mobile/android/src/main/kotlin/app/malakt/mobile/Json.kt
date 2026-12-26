package app.malakt.mobile

import org.json.JSONArray
import org.json.JSONObject

fun JSONObject.text(key: String) = if (isNull(key)) "" else get(key).toString()
fun JSONObject.obj(key: String): JSONObject = optJSONObject(key) ?: JSONObject()
fun JSONObject.rows(key: String): List<JSONObject> = optJSONArray(key)?.let { list -> List(list.length()) { list.getJSONObject(it) } }.orEmpty()
fun JSONObject.strings(key: String): List<String> = optJSONArray(key)?.let { list -> List(list.length()) { list.getString(it) } }.orEmpty()
fun JSONObject.grid(key: String): List<List<JSONObject>> = optJSONArray(key)?.let { list ->
    List(list.length()) { at -> list.getJSONArray(at).let { row -> List(row.length()) { row.getJSONObject(it) } } }
}.orEmpty()
fun JSONObject.words(key: String): List<List<String>> = optJSONArray(key)?.let { list ->
    List(list.length()) { at -> list.getJSONArray(at).let { row -> List(row.length()) { row.getString(it) } } }
}.orEmpty()
fun JSONObject.map(key: String): Map<String, String> = obj(key).let { row -> row.keys().asSequence().associateWith { row.text(it) } }

fun JSONObject.part(vararg keys: String) = JSONObject().also { for (key in keys) it.put(key, opt(key)) }

fun wrap(value: Any?): Any = when (value) {
    null -> JSONObject.NULL
    is Collection<*> -> JSONArray(value.map(::wrap))
    is Map<*, *> -> JSONObject().also { for ((key, item) in value) it.put(key.toString(), wrap(item)) }
    else -> value
}

fun json(vararg entries: Pair<String, Any?>) = JSONObject().also { for ((key, value) in entries) it.put(key, wrap(value)) }
fun JSONObject.with(vararg entries: Pair<String, Any?>) = JSONObject(toString()).also { for ((key, value) in entries) it.put(key, wrap(value)) }
fun JSONObject.holding(key: String, rows: List<JSONObject>) = JSONObject(this, keys().asSequence().toList().toTypedArray()).put(key, JSONArray(rows))
fun JSONObject.merged(other: JSONObject) = JSONObject(toString()).also { for (key in other.keys()) it.put(key, other.get(key)) }

fun native(action: String, vararg entries: Pair<String, Any?>) = json("op" to "native", "action" to action, *entries)
fun screen(view: String, vararg entries: Pair<String, Any?>) = json("op" to "screen", "view" to view, *entries)
fun edit(act: String, vararg entries: Pair<String, Any?>) = json("op" to "act", "act" to act, *entries)
fun pair(op: String, vararg entries: Pair<String, Any?>) = json("op" to op, *entries)

class Away(message: String) : IllegalStateException(message)
