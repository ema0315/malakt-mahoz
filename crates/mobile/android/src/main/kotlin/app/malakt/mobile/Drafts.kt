package app.malakt.mobile

import android.util.AtomicFile
import androidx.compose.runtime.mutableStateMapOf
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

class Drafts(private val folder: File) {
    private val kept = mutableStateMapOf<String, String>()
    private var profile = ""
    private var written = "{}"

    private fun file(profile: String) = AtomicFile(File(folder, "texts-$profile.json"))

    operator fun get(key: String) = kept[key].orEmpty()

    operator fun set(key: String, text: String) {
        if (text.isEmpty()) kept.remove(key) else kept[key] = text
    }

    fun load(profile: String) {
        this.profile = profile
        kept.clear()
        written = "{}"
        val file = file(profile)
        if (!file.baseFile.exists()) return earlier(AtomicFile(File(folder, "drafts-$profile.json")))
        written = file.readFully().toString(Charsets.UTF_8)
        val saved = JSONObject(written)
        for (key in saved.keys()) kept[key] = saved.text(key)
    }

    private fun earlier(file: AtomicFile) {
        if (!file.baseFile.exists()) return
        val entries = JSONArray(file.readFully().toString(Charsets.UTF_8))
        for (entry in List(entries.length(), entries::getJSONObject).reversed()) {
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

    fun save() {
        if (profile.isEmpty()) return
        val next = JSONObject(kept.toSortedMap() as Map<*, *>).toString()
        if (next == written) return
        val file = file(profile)
        val output = file.startWrite()
        try {
            output.write(next.toByteArray())
            file.finishWrite(output)
            written = next
        } catch (failure: Exception) {
            file.failWrite(output)
            throw failure
        }
    }
}
