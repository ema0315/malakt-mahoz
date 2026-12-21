package app.malakt.mobile

import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.net.URI
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONObject

data class Connection(
    val endpoint:String="https://api.openai.com/v1/chat/completions",
    val model:String="gpt-4.1-mini",
    val token:String="",
    val cwd:String?=null
) {
    fun json()=JSONObject().put("endpoint",endpoint).put("model",model).put("token",token).put("cwd",cwd)

    fun validate() {
        if(endpoint.startsWith(localAgent)) {
            require(Regex("acp://local/[a-zA-Z0-9_-]{1,48}/[a-f0-9]{64}").matches(endpoint) && token.isEmpty() && cwd==null && model.isNotBlank()) {
                "端末のエージェントとモデルを選択してください"
            }
            return
        }
        val uri=runCatching { URI(endpoint) }.getOrNull()
        val scheme=if(cwd!=null)"wss" else "https"
        require(uri!=null && uri.scheme==scheme && !uri.host.isNullOrEmpty() && uri.userInfo==null && uri.query==null && uri.fragment==null && model.isNotBlank() && (cwd==null || cwd.startsWith("/"))) {
            if(cwd==null)"認証情報を含まない HTTPS URL とモデルを指定してください" else "認証情報を含まない WSS URL、/ からの作業パスとモデルを指定してください"
        }
    }
}

const val localAgent="acp://local/"

class Connections(private val prefs:SharedPreferences) {
    private val alias="app.malakt.mobile.ai"
    private fun key():SecretKey {
        val store=KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias,null) as? SecretKey)?.let {return it}
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES,"AndroidKeyStore").run {
            init(KeyGenParameterSpec.Builder(alias,KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256).build())
            generateKey()
        }
    }

    fun read(profile:String):Connection? {
        val raw=prefs.getString("ai.$profile",null) ?: return null
        return try {
            val bytes=Base64.decode(raw,Base64.NO_WRAP)
            val cipher=Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE,key(),GCMParameterSpec(128,bytes,0,12))
            cipher.updateAAD(profile.toByteArray())
            val value=JSONObject(String(cipher.doFinal(bytes,12,bytes.size-12),Charsets.UTF_8))
            Connection(value.text("endpoint"),value.text("model"),value.text("token"),if(value.has("cwd"))value.text("cwd") else null)
        } catch (_:Exception) { error("保存した接続を開けません。AI の設定を確認してください") }
    }

    fun write(profile:String, config:Connection?) {
        val editor=prefs.edit()
        if(config==null) editor.remove("ai.$profile")
        else {
            config.validate()
            val cipher=Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE,key())
            check(cipher.iv.size==12)
            cipher.updateAAD(profile.toByteArray())
            val encrypted=cipher.iv+cipher.doFinal(config.json().toString().toByteArray())
            editor.putString("ai.$profile",Base64.encodeToString(encrypted,Base64.NO_WRAP))
        }
        check(editor.commit()) { "保存できませんでした" }
    }
}

data class Location(val tab:String="tasks",val page:String="")
data class WorkWindow(
    val terminal:TerminalSession=TerminalSession(),
    val name:String="",
    val current:Location=Location(),
    val back:List<Location> = emptyList(),
    val ahead:List<Location> = emptyList(),
    val workspace:String="",val query:String="",val filter:String="",val order:String=""
)

private fun Location.json()=JSONObject().put("tab",tab).put("page",page)
private fun JSONObject.location()=Location(text("tab"),text("page"))
fun WorkWindow.toRecord()=JSONObject().put("name",name).put("current",current.json())
    .put("workspace",workspace).put("query",query).put("filter",filter).put("order",order)
    .put("back",org.json.JSONArray(back.map {it.json()})).put("ahead",org.json.JSONArray(ahead.map {it.json()}))
fun JSONObject.toWorkWindow()=WorkWindow(name=text("name"),current=getJSONObject("current").location(),
    workspace=text("workspace"),query=text("query"),filter=text("filter"),order=text("order"),
    back=rows("back").map {it.location()},ahead=rows("ahead").map {it.location()})
