package app.malakt.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

class Github(private val m: Mobile) {
    var waiting by mutableStateOf(false)
        private set
    var code by mutableStateOf("")
        private set
    private var page = ""
    private var id = ""
    private var follower: Job? = null

    private fun key(profile: String = m.profile) = "github.$profile"

    val saved get() = runCatching { m.connections.read(key()) }.getOrNull()

    fun values(profile: String = m.profile): Map<String, String> =
        m.connections.read(key(profile))?.let { mapOf("account" to it.model, "github" to it.token) }.orEmpty() + ("pcSecret" to m.pcSecret())

    fun keep(account: JSONObject, profile: String) {
        val secret = account.text("secret")
        // https://docs.github.com/en/rest/using-the-rest-api/getting-started-with-the-rest-api
        m.connections.write(key(profile), if (secret.isEmpty()) null else Connection("https://api.github.com", account.text("account"), secret))
    }

    fun forget() = m.connections.write(key(), null)

    fun copy() = m.copy(code)

    fun open() {
        copy()
        m.browse(page)
    }

    suspend fun follow(id: String, show: (String) -> Unit = {}) {
        while (true) {
            delay(500)
            val now = m.send(native("gh", "command" to "output", "values" to json("id" to id)))
            show(now.text("output"))
            if (now.text("code").isEmpty() || now.text("code") == code) continue
            code = now.text("code")
            page = now.text("link")
            open()
        }
    }

    fun signIn() {
        if (waiting) return
        waiting = true
        val target = m.profile
        val own = UUID.randomUUID().toString()
        id = own
        follower = m.runUncounted { follow(own) }
        m.scope.launch {
            try {
                val account = m.send(native("gh", "command" to "sign_in", "values" to json("id" to own)), target)
                if (id == own) keep(account, target)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { if (id == own) m.fail(failure.message.orEmpty()) }
            finally { if (id == own) end() }
        }
    }

    private fun end() {
        follower?.cancel()
        follower = null
        id = ""
        code = ""
        page = ""
        waiting = false
    }

    fun cancel() {
        val own = id
        end()
        if (own.isNotEmpty()) stop(own)
    }

    fun stop(id: String) = m.run { m.send(native("gh", "command" to "stop", "values" to json("id" to id))) }
}
