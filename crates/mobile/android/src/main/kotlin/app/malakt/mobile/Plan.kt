package app.malakt.mobile

import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

// https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference
const val planEndpoint = "https://api.openai.com/v1/responses"

fun Connections.savePlan(profile: String, result: JSONObject) {
    require(result.text("secret").isNotBlank()) { tr("認証情報を取得できません") }
    write("plan.$profile", Connection(planEndpoint, "ChatGPT", result.text("secret"), provider = "session"))
}

fun Connections.plan(profile: String): Connection? = read("plan.$profile")?.takeIf { kept ->
    val secret = runCatching { JSONObject(kept.token) }.getOrNull()
    secret == null || !secret.isNull("refresh_token")
}

class Plan(private val m: Mobile) {
    var waiting by mutableStateOf(false)
        private set
    private var clock: Job? = null

    private fun saved() = runCatching { m.connections.read("plan.${m.profile}") }.getOrNull()

    val account get() = runCatching { m.connections.plan(m.profile) }.getOrNull()?.let { plan -> runCatching { JSONObject(plan.token).text("email") }.getOrDefault("").ifEmpty { "ChatGPT" } }

    private suspend fun ask(command: String) = m.send(native("account", "command" to command, "secret" to saved()?.token.orEmpty()))

    private fun row() = m.services().firstOrNull { it.text("kind") == "plan" }

    fun signIn() = m.run {
        val url = ask("begin").text("url")
        val parsed = Uri.parse(url)
        require(parsed.scheme == "https" && parsed.host == "auth.openai.com") { tr("サインインのページを開けませんでした") }
        m.browse(url)
        poll()
    }

    private fun poll() {
        clock?.cancel()
        waiting = true
        val target = m.profile
        clock = m.scope.launch {
            val own = coroutineContext[Job]
            try {
                while (waiting) {
                    delay(1000)
                    if (m.locked) continue
                    val reply = ask("poll")
                    if (target != m.profile) return@launch
                    if (reply.text("secret").isNotEmpty()) {
                        if (m.mirrored) hand(reply.text("secret"))
                        else {
                            m.connections.savePlan(target, reply)
                            row()?.let { m.keep(it, m.connection(it)) }
                        }
                    }
                    waiting = reply.optBoolean("pending")
                }
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { m.fail(failure.message.orEmpty()) }
            finally { if (clock == own) waiting = false }
        }
    }

    fun stop() {
        clock?.cancel()
        waiting = false
    }

    fun cancel() = m.run {
        stop()
        ask("cancel")
    }

    // https://developers.openai.com/siwc/ui-ux-guidelines
    fun usage() = m.browse("https://chatgpt.com/settings/usage")

    private fun hand(secret: String) = m.act("put", "kind" to "settings", "id" to "", "key" to "AiChatGpt", "value" to secret)

    fun signOut() = if (m.mirrored) hand("") else m.run {
        val done = ask("logout")
        m.connections.write("plan.${m.profile}", null)
        row()?.let { m.lists.keys.removeAll { key -> key.startsWith("${m.profile}.${it.text("id")}.") } }
        if (!done.optBoolean("revoked")) m.fail(tr("端末から削除しました。ChatGPT 側でも接続を解除してください。"))
    }
}
