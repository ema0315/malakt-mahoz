package app.malakt.mobile

import java.util.Locale
import org.json.JSONObject

object Words {
    private val blank = Regex("""\{([^{}|]*)(?:\|([^{}|]*)\|([^{}|]*))?\}""")
    private var english = emptyMap<String, String>()

    fun load() {
        val said = JSONObject(Main.call("", json("speak" to Locale.getDefault().toLanguageTag()).toString()))
        val words = said.optJSONObject("words") ?: JSONObject()
        english = words.keys().asSequence().associateWith { words.getString(it) }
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
