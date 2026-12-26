package app.malakt.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

class Sync(private val m: Mobile) {
    var part by mutableStateOf("tasks")
    var endpoint by mutableStateOf("")
    var addresses by mutableStateOf(emptyList<String>())
        private set
    var phase by mutableStateOf("")
        private set
    val told get() = mapOf("listening" to tr("接続を待っています"), "opening" to tr("接続しています"), "approving" to tr("相手の承認を待っています"))[phase].orEmpty()
    var code by mutableStateOf("")
        private set
    var address by mutableStateOf("")
        private set
    var changes by mutableStateOf(emptyList<JSONObject>())
        private set
    val choices = mutableStateMapOf<Int, Boolean>()
    private var session = 0
    private var poller: Job? = null

    fun listen() = m.run {
        val turn = session
        val found = m.send(pair("addresses")).strings("addresses")
        if (turn != session) return@run
        check(found.isNotEmpty()) { tr("Wi-Fi または有線 LAN に接続していません") }
        if (found.size == 1) connect(found.first() + ":0", true) else addresses = found
    }

    fun start(host: String, listen: Boolean) = m.run { connect(host, listen) }

    private suspend fun connect(host: String, listen: Boolean) {
        val turn = ++session
        addresses = emptyList()
        phase = if (listen) "listening" else "opening"
        val info = try {
            m.send(pair("start", "selection" to part, "address" to host, "listen" to listen))
        } catch (failure: Exception) {
            if (turn == session) cancel()
            throw failure
        }
        if (turn != session) return
        address = info.text("address")
        poller = m.scope.launch {
            try {
                while (turn == session) {
                    delay(300)
                    val event = m.send(pair("poll"))
                    if (turn != session) break
                    if (event.has("code")) {
                        code = event.text("code")
                        phase = "compare"
                    }
                    if (event.has("changes")) {
                        changes = event.rows("changes")
                        phase = "check"
                        break
                    }
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                if (session == turn) {
                    cancel()
                    m.fail(failure.message ?: tr("接続が終了しました"))
                }
            }
        }
    }

    fun approve() = m.run {
        val turn = session
        m.send(pair("approve", "code" to code))
        if (turn == session && phase == "compare") phase = "approving"
    }

    fun apply() = m.run {
        val turn = session
        val picks = changes.indices.filter { changes[it].optBoolean("conflict") }.map { choices.getValue(it) }
        m.send(pair("apply", "choices" to picks))
        if (turn == session) {
            cancel()
            m.load()
            m.say(tr("同期しました"))
        }
    }

    fun cancel() {
        val running = phase.isNotEmpty() || addresses.isNotEmpty()
        session++
        poller?.cancel()
        addresses = emptyList()
        code = ""
        phase = ""
        address = ""
        changes = emptyList()
        choices.clear()
        if (running) m.scope.launch { runCatching { m.send(pair("cancel")) } }
    }
}
