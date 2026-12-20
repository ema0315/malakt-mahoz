package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
fun CalDavSettings(m:Mobile) {
    val profile=m.profile
    val prefix="caldav.$profile."
    val scope=rememberCoroutineScope()
    var result by remember { mutableStateOf(JSONObject()) }
    var name by remember {mutableStateOf("")}
    var endpoint by remember {mutableStateOf("")}
    var user by remember {mutableStateOf("")}
    var secret by remember {mutableStateOf("")}
    var selected by remember {mutableStateOf("")}
    var replacement by remember {mutableStateOf("")}
    var remove by remember {mutableStateOf("")}
    var status by remember {mutableStateOf("")}
    var busy by remember {mutableStateOf(false)}
    fun run(command:String,account:JSONObject=JSONObject(),calendar:String="",workspace:String="") {
        if(busy || m.locked) return
        busy=true
        val id=account.text("id")
        scope.launch {
            try {
                val v=JSONObject().put("id",id).put("calendar",calendar).put("workspace",workspace)
                if(command=="add") v.put("name",name).put("endpoint",endpoint).put("model",user).put("token",secret)
                if(command=="refresh" || command=="sync") {
                    val saved=m.connections.read(prefix+id)
                    val password=when {
                        selected==id && replacement.isNotEmpty() -> replacement
                        saved!=null && saved.endpoint==account.text("endpoint") && saved.model==account.text("model") -> saved.token
                        else -> { selected=id; error("パスワードを再入力してください") }
                    }
                    v.put("endpoint",account.text("endpoint")).put("model",account.text("model")).put("token",password)
                }
                val reply=m.send(native("caldav").put("command",command).put("values",v),profile)
                if(command=="remove") m.connections.write(prefix+id,null)
                if(profile!=m.profile || m.locked) return@launch
                result=reply
                status=reply.text("message")
                if(command=="add" || command=="refresh") {
                    val key=if(command=="add")reply.text("added") else id
                    val row=reply.rows("accounts").first {it.text("id")==key}
                    m.connections.write(prefix+key,Connection(row.text("endpoint"),row.text("model"),v.text("token")))
                    if(command=="add") { name=""; endpoint=""; user=""; secret="" }
                    selected=""
                    replacement=""
                }
                if(command=="sync") m.refresh()
            }catch(e:Exception){status=e.message.orEmpty()}finally{busy=false}
        }
    }
    LaunchedEffect(profile) { run("list") }
    if(remove.isNotEmpty()) AlertDialog(onDismissRequest={remove=""},title={Text("連携を解除しますか？")},
        confirmButton={Button(onClick={run("remove",JSONObject().put("id",remove));remove=""}) {Text("解除")}},
        dismissButton={TextButton(onClick={remove=""}) {Text("キャンセル")}})
    Column(verticalArrangement=Arrangement.spacedBy(6.dp)) {
        Text("CalDAV",style=MaterialTheme.typography.titleMedium)
        Text("ワークスペースを選び、今すぐ同期を押すとタスクを双方向に反映します。読み取り専用のカレンダーからは受信だけ行います。")
        result.rows("accounts").forEach { a ->
            val id=a.text("id")
            Text(a.text("name")+"　"+a.text("model")+"\n"+a.text("endpoint"))
            a.rows("calendars").forEach { c ->
                val spaces=result.rows("workspaces")
                val space=spaces.firstOrNull {it.text("id")==c.text("workspace")}
                var open by remember(c.text("id")) {mutableStateOf(false)}
                Text(c.text("name")+if(c.optBoolean("read"))"（読み取り専用）" else "")
                Box {
                    OutlinedButton(onClick={open=true},enabled=!busy) {Text(space?.text("name") ?: "同期しない")}
                    DropdownMenu(expanded=open,onDismissRequest={open=false}) {
                        DropdownMenuItem(text={Text("同期しない")},onClick={open=false;run("link",a,c.text("id"))})
                        spaces.forEach { w -> DropdownMenuItem(text={Text(w.text("name"))},onClick={open=false;run("link",a,c.text("id"),w.text("id"))}) }
                    }
                }
            }
            if(selected==id) {
                OutlinedTextField(replacement,{replacement=it},label={Text("新しいパスワード")},visualTransformation=PasswordVisualTransformation(),singleLine=true)
                Button(onClick={run("refresh",a)},enabled=!busy && replacement.isNotEmpty()) {Text("認証して保存")}
            }else{
                Button(onClick={run("sync",a)},enabled=!busy) {Text("今すぐ同期")}
                TextButton(onClick={run("refresh",a)},enabled=!busy) {Text("カレンダーを再取得")}
            }
            TextButton(onClick={replacement="";selected=if(selected==id)"" else id},enabled=!busy) {Text(if(selected==id)"変更を取り消す" else "パスワードを変更")}
            TextButton(onClick={remove=id},enabled=!busy){Text("連携を解除")}
            HorizontalDivider()
        }
        Text("アカウントを追加")
        OutlinedTextField(name,{name=it},label={Text("表示名")},singleLine=true)
        OutlinedTextField(endpoint,{endpoint=it;secret=""},label={Text("サーバーの HTTPS URL")},singleLine=true)
        OutlinedTextField(user,{user=it},label={Text("ユーザー名")},singleLine=true)
        OutlinedTextField(secret,{secret=it},label={Text("パスワード")},visualTransformation=PasswordVisualTransformation(),singleLine=true)
        Text("パスワードはこの端末内で暗号化して保存します。")
        if(busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        Text(status)
        Button(onClick={run("add")},enabled=!busy && endpoint.isNotBlank() && user.isNotBlank() && secret.isNotEmpty()) {Text("接続して保存")}
    }
}
