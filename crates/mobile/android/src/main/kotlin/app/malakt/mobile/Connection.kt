package app.malakt.mobile

import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONObject

const val pcAgent = "acp://pc"
private const val SEAL = "AES/GCM/NoPadding"
private const val NONCE = 12

data class Connection(
    val endpoint: String,
    val model: String,
    val token: String = "",
    val provider: String? = null,
    val nickname: String? = null,
) {
    val plan get() = provider == "chatgpt" || (provider == null && endpoint == planEndpoint && token.isEmpty())
    val agent get() = endpoint == pcAgent
    val called get() = nickname?.takeIf { it.isNotEmpty() }

    fun json() = JSONObject(
        listOf("endpoint" to endpoint, "model" to model, "token" to token, "provider" to if (plan) "chatgpt" else provider)
            .filter { it.second != null }.toMap(),
    )

    fun selection(options: List<JSONObject>): String = when {
        provider != null -> provider
        plan -> "chatgpt"
        else -> options.firstOrNull { endpoint.isNotBlank() && it.text("url") == endpoint }?.text("id") ?: "custom"
    }

    fun link(kind: String) = json("kind" to kind, "endpoint" to endpoint, "model" to model, "provider" to provider, "key" to token.isNotEmpty())

    fun validate() {
        val fault = JSONObject(Main.call("", json("judge" to "link", "link" to link("")).toString())).text("fault")
        require(fault.isEmpty()) { fault }
    }

    companion object {
        fun make(row: JSONObject) = Connection(row.text("url"), row.text("model"), provider = row.text("id"))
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
    private var linked = "" to ""

    var linkKey: String
        get() {
            val raw = prefs.getString("link.key", null) ?: return ""
            linked.takeIf { it.first == raw }?.let { return it.second }
            return try { unseal("link", raw).also { linked = raw to it } } catch (_: Exception) { error(tr("保存した PC の鍵を開けません。PC を追加し直してください")) }
        }
        set(next) = check(prefs.edit().putString("link.key", seal("link", next)).commit()) { tr("保存できませんでした") }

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
                val url = row.text("endpoint")
                if (url != pcAgent && (url.startsWith("acp:") || url.startsWith("wss:"))) Connection(pcAgent, "default", provider = part("provider"))
                else Connection(url, row.text("model"), row.text("token"), part("provider"), part("nickname"))
            } catch (_: Exception) {
                error(tr("保存した接続を開けません。AI の設定で選び直してください"))
            }
        }
    }

    val paired get() = prefs.contains("link.key")

    val endpoints: List<String>
        get() {
            stamp
            return under("ai.").mapNotNull { name -> runCatching { read(name) }.getOrNull()?.endpoint }.filter { it.isNotEmpty() }.distinct().sorted()
        }

    private fun under(head: String) = prefs.all.keys.filter { it.startsWith(head) }.map { it.removePrefix(head) }

    fun handed(profile: String, options: List<JSONObject>): JSONObject {
        val chosen = read(profile)?.selection(options).orEmpty()
        val kept = under("ai.option.").filter { it.endsWith(".$profile") }.map { it.removeSuffix(".$profile") }
        val logins = (kept + chosen).filter { it.isNotEmpty() }.distinct().mapNotNull { id ->
            option(profile, id, options)?.let { json("service" to id, "url" to it.endpoint, "model" to it.model, "name" to it.called.orEmpty(), "key" to it.token, "chosen" to (id == chosen)) }
        }
        val caldav = under("ai.caldav.$profile.").associateWith { read("caldav.$profile.$it")?.token.orEmpty() }
        val certs = under("secret.cert.$profile.").associateWith { secret("cert.$profile.$it").orEmpty() }
        return json("logins" to logins, "plan" to plan(profile)?.token.orEmpty(), "caldav" to JSONObject(caldav), "certs" to JSONObject(certs))
    }

    fun secret(name: String): String? {
        val raw = prefs.getString("secret.$name", null) ?: return null
        return try { unseal(name, raw) } catch (_: Exception) { error(tr("保存したパスワードを開けません。証明書を追加し直してください")) }
    }

    fun keepSecret(name: String, text: String?) {
        val editor = prefs.edit()
        if (text == null) editor.remove("secret.$name") else editor.putString("secret.$name", seal(name, text))
        check(editor.commit()) { tr("保存できませんでした") }
    }

    fun option(profile: String, id: String, options: List<JSONObject>): Connection? =
        (read(profile)?.takeIf { it.selection(options) == id }) ?: read("option.$id.$profile")?.takeIf { it.selection(options) == id }

    fun choose(profile: String, options: List<JSONObject>, next: Connection?) {
        next?.validate()
        require(next?.plan != true || plan(profile) != null) { tr("ChatGPT アカウントでサインインしてください") }
        val old = read(profile)
        if (next != null && old != null && old.selection(options) != next.selection(options)) write("option.${old.selection(options)}.$profile", old)
        write(profile, next)
    }

    fun hold(profile: String, id: String, options: List<JSONObject>, next: Connection) {
        val chosen = read(profile)?.selection(options) == id
        write(if (chosen) profile else "option.$id.$profile", next, unfinished = true)
    }

    fun write(name: String, config: Connection?, unfinished: Boolean = false) {
        val editor = prefs.edit()
        if (config == null) editor.remove("ai.$name")
        else {
            if (!unfinished) config.validate()
            editor.putString("ai.$name", seal(name, config.json().with("nickname" to config.nickname).toString()))
        }
        check(editor.commit()) { tr("保存できませんでした") }
        opened.clear()
        stamp++
    }
}
