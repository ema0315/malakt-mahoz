package app.malakt.mobile

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.util.Locale
import org.json.JSONObject

object Words {
    private val blank = Regex("""\{([^{}|]*)(?:\|([^{}|]*)\|([^{}|]*))?\}""")
    private const val KEY = "language"
    private var english by mutableStateOf(emptyMap<String, String>())
    var languages by mutableStateOf(emptyList<JSONObject>())
        private set
    var chosen by mutableStateOf("")
        private set

    private fun kept(context: Context) = context.getSharedPreferences("profiles", 0)

    fun load(context: Context? = null) {
        chosen = context?.let(::kept)?.getString(KEY, "").orEmpty()
        val asked = json("speak" to Locale.getDefault().toLanguageTag())
        if (chosen.isNotEmpty()) asked.put("chosen", chosen)
        if (context != null) asked.put("profile", File(context.filesDir, "${kept(context).getString("current", "data")}.sqlite3").absolutePath)
        val said = JSONObject(Main.call("", asked.toString()))
        languages = said.rows("languages")
        val words = said.optJSONObject("words") ?: JSONObject()
        english = words.keys().asSequence().associateWith { words.getString(it) }
    }

    fun choose(context: Context, code: String) {
        kept(context).edit().apply { if (code.isEmpty()) remove(KEY) else putString(KEY, code) }.apply()
        load(context)
    }

    fun told(ja: String, of: String) = english["$ja@$of"].takeIf { of.isNotEmpty() } ?: english[ja] ?: ja

    fun fill(template: String, values: Array<out Pair<String, Any?>>) = blank.replace(template) { found ->
        val (name, one, other) = found.destructured
        val value = values.firstOrNull { it.first == name }?.second?.toString()
        when {
            value == null -> found.value
            found.groups[2] == null -> value
            value == "1" -> one
            else -> other
        }
    }
}

fun tr(ja: String, vararg values: Pair<String, Any?>) = tr(ja, "", *values)

fun tr(ja: String, of: String, vararg values: Pair<String, Any?>): String {
    val told = Words.told(ja, of)
    return if (values.isEmpty()) told else Words.fill(told, values)
}
