package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.*
import java.io.File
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
    val context=LocalContext.current
    var provider by remember {mutableStateOf("caldav")}
    var destination by remember {mutableStateOf("")}
    val login=provider in setOf("caldav","fastmail","nextcloud")
    val project=provider in setOf("redmine","backlog")
    val needsServer=project || provider in setOf("caldav","nextcloud","slack")
    fun run(command:String,account:JSONObject=JSONObject(),calendar:String="",workspace:String="",uri:Uri?=null) {
        if(busy || m.locked) return
        busy=true
        val id=account.text("id")
        scope.launch {
            var file:File?=null
            try {
                val v=JSONObject().put("id",id).put("calendar",calendar).put("workspace",workspace)
                if(command=="add") v.put("name",name).put("provider",provider).put("endpoint",endpoint).put("model",user).put("token",secret)
                if(command=="import"){
                    v.put("provider",provider).put("endpoint",endpoint).put("workspace",destination)
                    if(uri==null){
                        v.put("provider",if(endpoint.isEmpty())"slack_reminder" else "slack_list").put("token",secret)
                    }else{
                        val path=File.createTempFile("intake-", ".data",context.cacheDir)
                        file=path
                        withContext(Dispatchers.IO){
                            context.contentResolver.openInputStream(uri)!!.use {input->
                                path.outputStream().use {out->
                                    val buffer=ByteArray(32768)
                                    var total=0L
                                    while(true){
                                        ensureActive()
                                        val n=input.read(buffer)
                                        if(n<0)break
                                        total+=n
                                        require(total<=200L*1024*1024) {"ファイルが大きすぎます"}
                                        out.write(buffer,0,n)
                                    }
                                }
                            }
                        }
                        v.put("path",path.absolutePath)
                    }
                }
                if(command=="refresh" || command=="sync") {
                    val saved=m.connections.read(prefix+id)
                    val password=when {
                        selected==id && replacement.isNotEmpty() -> replacement
                        saved!=null && saved.endpoint==account.text("server") && saved.model==account.text("binding") -> saved.token
                        else -> { selected=id; error("認証情報を再入力してください") }
                    }
                    v.put("endpoint",account.text("endpoint")).put("model",account.text("model")).put("token",password)
                }
                if(profile!=m.profile || m.locked)return@launch
                val reply=m.send(native("caldav").put("command",command).put("values",v),profile)
                if(command=="remove") m.connections.write(prefix+id,null)
                if(profile!=m.profile || m.locked) return@launch
                result=reply
                status=reply.text("message")
                if(command=="add" || command=="refresh") {
                    val key=if(command=="add")reply.text("added") else id
                    val row=reply.rows("accounts").first {it.text("id")==key}
                    m.connections.write(prefix+key,Connection(row.text("server"),row.text("binding"),v.text("token")))
                    if(command=="add") { name=""; endpoint=""; user=""; secret="" }
                    selected=""
                    replacement=""
                }
                if(command=="sync" || command=="import") m.refresh()
            }catch(e:Exception){status=e.message.orEmpty()}finally{file?.delete();busy=false}
        }
    }
    val picker=rememberLauncherForActivityResult(OpenDocument()) {uri-> if(uri!=null)run("import",uri=uri)}
    LaunchedEffect(profile) { run("list") }
    if(remove.isNotEmpty()) AlertDialog(onDismissRequest={remove=""},title={Text("連携を解除しますか？")},
        confirmButton={Button(onClick={run("remove",JSONObject().put("id",remove));remove=""}) {Text("解除")}},
        dismissButton={TextButton(onClick={remove=""}) {Text("キャンセル")}})
    Column(verticalArrangement=Arrangement.spacedBy(6.dp)) {
        Text("連携",style=MaterialTheme.typography.titleMedium)
        Text("ワークスペースを選び、今すぐ同期を押すとタスクを双方向に反映します。読み取り専用のカレンダーからは受信だけ行います。")
        result.rows("accounts").forEach { a ->
            val id=a.text("id")
            Text(a.text("service")+" · "+a.text("name")+"　"+a.text("model")+"\n"+a.text("server"))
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
                OutlinedTextField(replacement,{replacement=it},label={Text("新しいパスワード・トークン")},visualTransformation=PasswordVisualTransformation(),singleLine=true)
                Button(onClick={run("refresh",a)},enabled=!busy && replacement.isNotEmpty()) {Text("認証して保存")}
            }else{
                Button(onClick={run("sync",a)},enabled=!busy) {Text("今すぐ同期")}
                TextButton(onClick={run("refresh",a)},enabled=!busy) {Text("一覧を再取得")}
            }
            TextButton(onClick={replacement="";selected=if(selected==id)"" else id},enabled=!busy) {Text(if(selected==id)"変更を取り消す" else "認証情報を変更")}
            TextButton(onClick={remove=id},enabled=!busy){Text("連携を解除")}
            HorizontalDivider()
        }
        Text("アカウントを追加")
        Choice("サービス",provider,result.rows("services").associate {it.text("id") to it.text("name")}) {
            if(!busy && provider!=it) {provider=it; endpoint="";user="";secret="";status=""}
        }
        OutlinedTextField(name,{name=it},label={Text("表示名")},singleLine=true)
        if(needsServer)OutlinedTextField(endpoint,{endpoint=it;secret=""},label={Text(if(provider=="slack")"リストの URL または ID" else "サーバーの HTTPS URL")},singleLine=true)
        if(login)OutlinedTextField(user,{user=it},label={Text("ユーザー名")},singleLine=true)
        OutlinedTextField(secret,{secret=it},label={Text(if(login)"パスワード" else if(project)"API キー" else "アクセストークン")},visualTransformation=PasswordVisualTransformation(),singleLine=true)
        Text("認証情報はこの端末内で暗号化して保存します。同期すると、選んだワークスペースのタスクが接続先に送られます。")
        if(busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        Text(status)
        Button(onClick={run("add")},enabled=!busy && (!needsServer || endpoint.isNotBlank()) && (!login || user.isNotBlank()) && secret.isNotBlank()) {Text("接続して保存")}
        if(!login){
            HorizontalDivider()
            Text("一度だけ取り込む")
            Choice("取り込み先",destination,mapOf("" to "新しいワークスペース")+result.rows("workspaces").associate {it.text("id") to it.text("name")}){destination=it}
            if(provider=="slack"){
                Button(onClick={run("import")},enabled=!busy && secret.isNotBlank()){Text(if(endpoint.isBlank())"リマインダーを取り込む" else "リストを取り込む")}
            }else{
                Text("ファイルの取り込みに認証情報は不要です。")
                Button(onClick={picker.launch(arrayOf("*/*"))},enabled=!busy){Text("ファイルを選んで取り込む")}
            }
        }
    }
}
