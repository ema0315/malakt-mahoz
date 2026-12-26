package app.malakt.mobile

import android.util.AtomicFile
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.snapshots.Snapshot
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

class Drafts(private val folder: File) {
    private val kept = mutableStateMapOf<String, String>()
    val left = mutableStateListOf<JSONObject>()
    private var profile = ""
    private var written = "{}"

    private fun file(profile: String) = AtomicFile(File(folder, "texts-$profile.json"))

    operator fun get(key: String) = kept[key].orEmpty()

    fun peek(key: String) = Snapshot.withoutReadObservation { this[key] }

    operator fun set(key: String, text: String) {
        if (text.isEmpty()) kept.remove(key) else kept[key] = text
    }

    fun about(key: String): List<JSONObject> {
        val links = JSONArray(this["about:$key"].ifEmpty { return emptyList() })
        return List(links.length(), links::getJSONObject)
    }

    fun hold(key: String, about: List<JSONObject>) {
        this["about:$key"] = if (about.isEmpty()) "" else JSONArray(about).toString()
    }

    fun move(from: String, to: String) {
        val text = this[from]
        val links = about(from)
        if (from == to || (text.isEmpty() && links.isEmpty())) return
        this[from] = ""
        hold(from, emptyList())
        hold(to, (links + about(to)).distinctBy { it.text("url") })
        this[to] = listOf(text, this[to]).filter { it.isNotEmpty() }.joinToString("\n")
    }

    fun load(profile: String) {
        this.profile = profile
        kept.clear()
        left.clear()
        written = "{}"
        val old = old(profile)
        left += old.mapNotNull(::unfinished)
        val file = file(profile)
        if (!file.baseFile.exists()) return earlier(old)
        written = file.readFully().toString(Charsets.UTF_8)
        val saved = JSONObject(written)
        for (key in saved.keys()) kept[key] = saved.text(key)
    }

    private fun oldFile(profile: String) = AtomicFile(File(folder, "drafts-$profile.json"))

    private fun old(profile: String): List<JSONObject> {
        val file = oldFile(profile)
        if (!file.baseFile.exists()) return emptyList()
        val entries = JSONArray(file.readFully().toString(Charsets.UTF_8))
        return List(entries.length(), entries::getJSONObject)
    }

    private fun unfinished(entry: JSONObject): JSONObject? {
        val source = entry.obj("source")
        val before = source.map("values")
        val moved = if (source.text("id").isEmpty()) emptySet() else setOf("comment")
        val values = entry.map("values").filterKeys { it !in moved }
        if (source.text("kind") == "chat" || values.all { (key, value) -> before[key] == value }) return null
        return entry.with("values" to values)
    }

    fun drop(entry: JSONObject) {
        save()
        write(oldFile(profile), JSONArray(left.filter { it !== entry }).toString())
        left.remove(entry)
    }

    private fun earlier(entries: List<JSONObject>) {
        for (entry in entries.reversed()) {
            val source = entry.obj("source")
            val values = entry.obj("values")
            val id = source.text("id")
            when (source.text("kind")) {
                "chat" -> this["chat:${id.ifEmpty { source.text("bot") }}"] = values.text("message")
                "task" -> if (id.isNotEmpty()) this["comment:$id"] = values.text("comment")
            }
        }
    }

    fun restore(profile: String, key: String, text: String) {
        val drafts = Drafts(folder)
        drafts.load(profile)
        if (drafts[key].isNotEmpty()) return
        drafts[key] = text
        drafts.save()
    }

    fun put(profile: String, key: String, text: String) {
        val drafts = Drafts(folder)
        drafts.load(profile)
        drafts[key] = text
        drafts.save()
    }

    fun copy(from: String, to: String) {
        for (kind in listOf(::file, ::oldFile)) {
            val kept = kind(from)
            if (kept.baseFile.exists()) write(kind(to), kept.readFully().toString(Charsets.UTF_8))
        }
    }

    fun save() {
        if (profile.isEmpty()) return
        val next = JSONObject(kept.toSortedMap() as Map<*, *>).toString()
        if (next == written) return
        write(file(profile), next)
        written = next
    }

    private fun write(file: AtomicFile, text: String) {
        val output = file.startWrite()
        try {
            output.write(text.toByteArray())
            file.finishWrite(output)
        } catch (failure: Exception) {
            file.failWrite(output)
            throw failure
        }
    }
}

fun Mobile.keepDraft(target: String, key: String, text: String) {
    if (target == profile) drafts[key] = text else drafts.put(target, key, text)
}
