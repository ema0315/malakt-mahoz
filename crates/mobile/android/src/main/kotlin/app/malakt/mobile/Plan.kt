package app.malakt.mobile

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.*
import org.json.JSONObject

const val planEndpoint="https://api.openai.com/v1/responses"

fun Connections.savePlan(profile:String,result:JSONObject){
    require(result.text("secret").isNotBlank()) {"認証情報を取得できません"}
    write("plan.$profile",Connection(planEndpoint,"ChatGPT",result.text("secret"),provider="session"))
}

@Composable
fun PlanSettings(m:Mobile,signed:Boolean,onSigned:(Boolean)->Unit) {
    val context=LocalContext.current
    val scope=rememberCoroutineScope()
    val profile=m.profile
    val key="plan.$profile"
    var waiting by remember {mutableStateOf(false)}
    var busy by remember {mutableStateOf(false)}
    var note by remember {mutableStateOf("")}
    var confirm by remember {mutableStateOf(false)}
    suspend fun run(command:String) {
        if(m.locked || m.profile!=profile || busy)return
        busy=true
        try {
            val saved=m.connections.read(key)
            onSigned(saved!=null)
            val result=m.send(native("account").put("command",command).put("secret",saved?.token.orEmpty()),profile)
            if(command=="logout"){
                m.connections.write(key,null)
                m.modelCache.remove("$profile.chatgpt.$planEndpoint")
                onSigned(false)
                note=if(result.optBoolean("revoked"))"サインアウトしました" else "端末から削除しました。ChatGPT 側でも接続を解除してください。"
                return
            }
            if(result.text("secret").isNotEmpty()) {
                m.connections.savePlan(profile,result)
                onSigned(true)
                note="サインインしました。モデルを選んで保存してください。"
            }
            if(command=="begin"){
                val url=Uri.parse(result.text("url"))
                require(url.scheme=="https" && url.host=="auth.openai.com")
                context.startActivity(Intent(Intent.ACTION_VIEW,url))
                waiting=true
                note=""
            }else waiting=result.optBoolean("pending")
        }catch(e:CancellationException){throw e}
        catch(e:Exception){note=e.message.orEmpty();waiting=false}finally{busy=false}
    }
    LaunchedEffect(profile,m.locked){if(!m.locked)run("status")}
    LaunchedEffect(waiting,m.locked){
        while(waiting && !m.locked && isActive){delay(1000);if(waiting)run("poll")}
    }
    Column {
        Text("ChatGPT アカウント",style=MaterialTheme.typography.titleMedium)
        if(!signed) Text("ChatGPT のプランで利用します。API キーは不要です。")
        if(note.isNotEmpty())Text(note)
        if(waiting){
            Text("ブラウザで許可したあと、この画面に戻ってください。")
            TextButton(onClick={scope.launch {run("cancel")}},enabled=!busy){Text("キャンセル")}
        }else if(signed){
            Text("サインイン中")
            TextButton(onClick={confirm=true},enabled=!busy){Text("サインアウト")}
        }else Button(onClick={scope.launch{run("begin")}},enabled=!busy){Text("ChatGPT にサインイン")}
        if(signed)TextButton(onClick={try{
            context.startActivity(Intent(Intent.ACTION_VIEW,Uri.parse("https://chatgpt.com/settings/usage")))
        }catch(e:Exception){note=e.message.orEmpty()}}){Text("使用量を確認する")}
    }
    if(confirm)AlertDialog(onDismissRequest={confirm=false},title={Text("サインアウトしますか？")},
        confirmButton={Button(onClick={confirm=false;scope.launch{run("logout")}}){Text("サインアウト")}},
        dismissButton={TextButton(onClick={confirm=false}){Text("キャンセル")}})
}
