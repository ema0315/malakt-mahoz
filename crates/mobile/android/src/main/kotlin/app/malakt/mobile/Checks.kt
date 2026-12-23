package app.malakt.mobile

import android.content.SharedPreferences
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue

object Checks {
    private var turns by mutableIntStateOf(0)
    private val running = mutableSetOf<String>()

    fun begin(target: String) = running.add(target)

    fun finish(target: String) {
        running.remove(target)
    }

    fun record(prefs: SharedPreferences, target: String, job: String, ok: Boolean, why: String = "") {
        if (ok || why.isBlank()) return dismiss(prefs, target, job)
        prefs.edit().putString("why.$target.$job", why).apply()
        turns++
    }

    fun fault(prefs: SharedPreferences, target: String, job: String): String {
        turns
        return prefs.getString("why.$target.$job", "")!!
    }

    fun dismiss(prefs: SharedPreferences, target: String, job: String) {
        prefs.edit().remove("why.$target.$job").apply()
        turns++
    }
}
