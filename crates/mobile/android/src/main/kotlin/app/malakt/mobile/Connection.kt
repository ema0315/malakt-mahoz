package app.malakt.mobile

import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import java.net.URI
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONObject

const val localAgent = "acp://local/"
private const val SEAL = "AES/GCM/NoPadding"
private const val NONCE = 12

data class Connection(
    val endpoint: String,
    val model: String,
    val token: String = "",
    val cwd: String? = null,
    val provider: String? = null,
    val nickname: String? = null,
) {
    val plan get() = provider == "chatgpt" || (provider == null && endpoint == planEndpoint && token.isEmpty())
    val local get() = endpoint.startsWith(localAgent)
    val called get() = nickname?.takeIf { it.isNotEmpty() }

    fun json() = JSONObject(
        listOf("endpoint" to endpoint, "model" to model, "token" to token, "cwd" to cwd, "provider" to if (plan) "chatgpt" else provider)
            .filter { it.second != null }.toMap(),
    )

    fun selection(options: List<JSONObject>): String = when {
        provider != null -> provider
        plan -> "chatgpt"
        cwd != null -> "wss"
        local -> "acp"
        else -> options.firstOrNull { endpoint.isNotBlank() && it.text("url") == endpoint }?.text("id") ?: "custom"
    }

    fun validate() {
        require(model.isNotBlank()) { "モデルを選んでください" }
        if (plan) {
            require(endpoint == planEndpoint && token.isEmpty()) { "ChatGPT アカウントでサインインしてください" }
            return
        }
        if (local) {
            require(Regex("acp://local/[a-zA-Z0-9_-]{1,48}/[a-f0-9]{64}").matches(endpoint) && token.isEmpty() && cwd == null) { "端末内のエージェントを選んでください" }
            return
        }
        val uri = runCatching { URI(endpoint) }.getOrNull()
        val scheme = if (cwd != null) "wss" else "https"
        require(cwd == null || cwd.startsWith("/")) { "作業フォルダは / から始めてください" }
        require(uri != null && uri.scheme == scheme && !uri.host.isNullOrEmpty() && uri.userInfo == null && uri.query == null && uri.fragment == null) {
            "${scheme.uppercase()} の URL を入力してください"
        }
    }

    companion object {
        fun make(row: JSONObject, remote: Boolean = false): Connection {
            val wss = row.text("kind") == "wss" || (row.text("kind") == "agent" && remote)
            return Connection(if (wss) "wss://" else row.text("url"), row.text("model"), cwd = if (wss) "/" else null, provider = row.text("id"))
        }
    }
}

private fun stored(): SecretKey {
    val alias = "app.malakt.mobile.ai"
    val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    (store.getKey(alias, null) as? SecretKey)?.let { return it }
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
        init(
            KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).setKeySize(256).build(),
        )
        generateKey()
    }
}

class Connections(private val prefs: SharedPreferences, private val key: () -> SecretKey = ::stored) {
    private val opened = HashMap<String, Connection>()
    private var stamp by mutableIntStateOf(0)

    var linkKey: String
        get() {
            val raw = prefs.getString("link.key", null) ?: return ""
            return try { unseal("link", raw) } catch (_: Exception) { error("保存した PC の鍵を開けません。PC を追加し直してください") }
        }
        set(next) = check(prefs.edit().putString("link.key", seal("link", next)).commit()) { "保存できませんでした" }

    private fun unseal(name: String, raw: String): String {
        val bytes = Base64.decode(raw, Base64.NO_WRAP)
        val cipher = Cipher.getInstance(SEAL)
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes, 0, NONCE))
        cipher.updateAAD(name.toByteArray())
        return String(cipher.doFinal(bytes, NONCE, bytes.size - NONCE), Charsets.UTF_8)
    }

    private fun seal(name: String, text: String): String {
        val cipher = Cipher.getInstance(SEAL)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        check(cipher.iv.size == NONCE)
        cipher.updateAAD(name.toByteArray())
        return Base64.encodeToString(cipher.iv + cipher.doFinal(text.toByteArray()), Base64.NO_WRAP)
    }

    fun read(name: String): Connection? {
        stamp
        val raw = prefs.getString("ai.$name", null) ?: return null
        return opened.getOrPut(raw) {
            try {
                val row = JSONObject(unseal(name, raw))
                fun part(key: String) = row.text(key).ifEmpty { null }
                Connection(row.text("endpoint"), row.text("model"), row.text("token"), part("cwd"), part("provider"), part("nickname"))
            } catch (_: Exception) {
                error("保存した接続を開けません。AI の設定で選び直してください")
            }
        }
    }

    fun option(profile: String, id: String, options: List<JSONObject>): Connection? =
        (read(profile)?.takeIf { it.selection(options) == id }) ?: read("option.$id.$profile")?.takeIf { it.selection(options) == id }

    fun choose(profile: String, options: List<JSONObject>, next: Connection?) {
        next?.validate()
        require(next?.plan != true || read("plan.$profile") != null) { "ChatGPT アカウントでサインインしてください" }
        val old = read(profile)
        if (next != null && old != null && old.selection(options) != next.selection(options)) write("option.${old.selection(options)}.$profile", old)
        write(profile, next)
    }

    fun write(name: String, config: Connection?) {
        val editor = prefs.edit()
        if (config == null) editor.remove("ai.$name")
        else {
            config.validate()
            editor.putString("ai.$name", seal(name, config.json().with("nickname" to config.nickname).toString()))
        }
        check(editor.commit()) { "保存できませんでした" }
        opened.clear()
        stamp++
    }
}
