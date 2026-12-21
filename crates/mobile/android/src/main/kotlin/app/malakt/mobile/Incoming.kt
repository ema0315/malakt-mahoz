package app.malakt.mobile

import android.app.Notification
import android.content.Intent
import android.provider.Settings
import android.service.notification.NotificationListenerService
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.json.JSONObject

class NotificationReader:NotificationListenerService() {
    override fun onListenerConnected(){ current=this }
    override fun onListenerDisconnected(){ if(current===this)current=null }
    override fun onDestroy(){ if(current===this)current=null;super.onDestroy() }
    companion object {
        @Volatile private var current:NotificationReader?=null
        fun load():List<JSONObject>{
            val reader=current ?: error("OS の通知へのアクセスを許可してください")
            return reader.activeNotifications.map {entry->
                val n=entry.notification.extras
                JSONObject().put("source","os").put("app",entry.packageName)
                    .put("title",n.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty())
                    .put("body",n.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty())
            }
        }
    }
}

@Composable
fun RemoveFilter(m:Mobile,id:String){
    var confirm by remember {mutableStateOf(false)}
    val scope=rememberCoroutineScope()
    TextButton(onClick={confirm=true}){Text("ルールを削除")}
    if(confirm)AlertDialog(onDismissRequest={confirm=false},title={Text("ルールを削除しますか？")},
        confirmButton={Button(onClick={confirm=false;scope.launch{
            try{m.send(native("incoming").put("command","remove").put("values",JSONObject().put("id",id)));m.refresh()}
            catch(e:Exception){m.error=e.message.orEmpty()}
        }}){Text("削除")}},dismissButton={TextButton(onClick={confirm=false}){Text("キャンセル")}})
}

@Composable
fun IncomingList(m:Mobile){
    val scope=rememberCoroutineScope()
    val context=LocalContext.current
    var note by remember {mutableStateOf("")}
    var busy by remember {mutableStateOf(false)}
    Column(verticalArrangement=Arrangement.spacedBy(10.dp)){
        if(m.home.optJSONObject("jobs")?.optBoolean("os")==true){
            var expanded by remember(m.profile){mutableStateOf(false)}
            var app by remember(m.profile){mutableStateOf("")}
            var subject by remember(m.profile){mutableStateOf("")}
            var body by remember(m.profile){mutableStateOf("")}
            TextButton(onClick={expanded=!expanded}){Text("通知を貼り付ける")}
            if(expanded){
                OutlinedTextField(app,{app=it},label={Text("通知元のアプリ")})
                OutlinedTextField(subject,{subject=it},label={Text("件名")})
                OutlinedTextField(body,{body=it},label={Text("通知本文")})
                Button(enabled=!busy && app.isNotBlank() && (subject.isNotEmpty() || body.isNotEmpty()),onClick={
                    val target=m.profile
                    val fields=JSONObject().put("source","os").put("app",app).put("title",subject).put("body",body)
                    scope.launch{
                        if(m.locked || m.profile!=target)return@launch
                        busy=true
                        try{
                            val result=m.send(native("incoming").put("command","capture").put("values",fields),target)
                            if(m.locked || m.profile!=target)return@launch
                            if(result.optBoolean("changed")){
                                subject=""
                                body=""
                                note="ルールに一致した通知を追加しました"
                                m.refresh()
                            }else note="ルールに一致しないか、取り込み済みです"
                        }catch(e:Exception){note=e.message.orEmpty()}finally{busy=false}
                    }
                }){Text("ルールを照合して取り込む")}
            }
            Text("取得を押すと、通知欄のアプリ識別子と件名・本文を照合します。ルールに一致した通知をこのプロファイルに保存します。")
            TextButton(onClick={try {context.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))}catch(e:Exception){note=e.message.orEmpty()}}){Text("通知へのアクセスを設定")}
            Button(onClick={scope.launch{
                busy=true
                val target=m.profile
                try {
                    var count=0
                    for(item in NotificationReader.load()){
                        if(m.profile!=target || m.locked)break
                        if(m.send(native("incoming").put("command","capture").put("values",item),target).optBoolean("changed"))count++
                    }
                    note="ルールに一致した新しい通知　$count 件"
                    m.refresh()
                }catch(e:Exception){note=e.message.orEmpty()}finally{busy=false}
            }},enabled=!busy){Text("OS の通知を取得")}
        }
        Text(note)
        if(m.home.rows("caught").isEmpty())Text("一致した通知はありません。外部通知のルールを追加して有効にしてください。")
        m.home.rows("caught").forEach {item->
            Text(item.text("app")+"　"+item.text("rule"),style=MaterialTheme.typography.bodySmall)
            Text(item.text("name"),style=MaterialTheme.typography.titleMedium)
            SelectionContainer { Text(item.text("body")) }
            Button(onClick={m.notificationDraft(item.text("id"))}) {Text("メイン bot に送る下書きを開く")}
            TextButton(onClick={scope.launch{
                try{m.send(native("incoming").put("command","dismiss").put("values",JSONObject().put("id",item.text("id"))));m.refresh()}
                catch(e:Exception){note=e.message.orEmpty()}
            }}){Text("一覧から削除")}
            HorizontalDivider()
        }
    }
}
