package app.malakt.mobile

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.intl.LocaleList
import java.io.File
import java.util.Locale
import org.json.JSONObject

object Words {
    private val blank = Regex("""\{([^{}|]*)(?:\|([^{}|]*)\|([^{}|]*))?\}""")
    private const val KEY = "language"
    private var english by mutableStateOf(emptyMap<String, String>())
    var languages by mutableStateOf(emptyList<JSONObject>())
        private set
    var grown by mutableStateOf(false)
        private set
    var greetings by mutableStateOf(emptyList<String>())
        private set
    var chosen by mutableStateOf("")
        private set
    private var lang by mutableStateOf("ja")
    val script get() = when (lang) {
        "zh-hans" -> LocaleList("zh-Hans-CN")
        "zh-hant" -> LocaleList("zh-Hant-TW")
        "ko" -> LocaleList("ko-KR")
        else -> null
    }

    private fun kept(context: Context) = context.getSharedPreferences("profiles", 0)

    class Heard(val lang: String, val chosen: String, val languages: List<JSONObject>, val grown: Boolean, val greetings: List<String>, val english: Map<String, String>)

    fun load(context: Context? = null) = take(ask(context, context?.let(::kept)?.getString("current", "data").orEmpty()))

    suspend fun heard(context: Context, profile: String) = offMain { ask(context, profile) }

    private fun ask(context: Context?, profile: String): Heard {
        val chosen = context?.let(::kept)?.getString(KEY, "").orEmpty()
        val asked = json("speak" to Locale.getDefault().toLanguageTag())
        if (chosen.isNotEmpty()) asked.put("chosen", chosen)
        if (context != null) asked.put("profile", File(context.filesDir, "$profile.sqlite3").absolutePath)
        val said = JSONObject(Main.call("", asked.toString()))
        val words = said.optJSONObject("words") ?: JSONObject()
        return Heard(said.optString("lang", "ja"), chosen, said.rows("languages"), said.optBoolean("grown"), said.strings("greetings"), words.keys().asSequence().associateWith { words.getString(it) })
    }

    fun take(heard: Heard) {
        lang = heard.lang
        chosen = heard.chosen
        languages = heard.languages
        grown = heard.grown
        greetings = heard.greetings
        english = heard.english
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
