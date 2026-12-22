package app.malakt.mobile

import android.util.AtomicFile
import androidx.compose.runtime.mutableStateMapOf
import java.io.File
import org.json.JSONObject

class Drafts(private val folder: File) {
    private val kept = mutableStateMapOf<String, String>()
    private var profile = ""
    private var written = "{}"

    private fun file(profile: String) = AtomicFile(File(folder, "drafts-$profile.json"))

    operator fun get(key: String) = kept[key].orEmpty()

    operator fun set(key: String, text: String) {
        if (text.isEmpty()) kept.remove(key) else kept[key] = text
    }

    fun load(profile: String) {
        this.profile = profile
        kept.clear()
        written = "{}"
        val file = file(profile)
        if (!file.baseFile.exists()) return
        written = file.readFully().toString(Charsets.UTF_8)
        val saved = JSONObject(written)
        for (key in saved.keys()) kept[key] = saved.text(key)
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
