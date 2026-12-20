package app.malakt.mobile

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.*
import org.json.JSONObject
import java.io.File

@Composable
fun ValuePicker(label:String,current:String,choices:List<Pair<String,String>>,choose:(String)->Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick={open=true},enabled=choices.isNotEmpty()) {
            Text(label+"　"+choices.find {it.first==current}?.second.orEmpty().ifEmpty {"選択"})
        }
        DropdownMenu(expanded=open,onDismissRequest={open=false}) {
            choices.forEach { (value,name)->DropdownMenuItem(text={Text(name)},onClick={open=false;choose(value)}) }
        }
    }
}

@Composable
fun PluginsScreen(m:Mobile,folders:Boolean){
    val context=LocalContext.current
    val scope=rememberCoroutineScope()
    var catalog by remember {mutableStateOf(JSONObject())}
    var selection by remember {mutableStateOf("")}
    var status by remember {mutableStateOf("")}
    var busy by remember {mutableStateOf(false)}
    var confirm by remember {mutableStateOf("")}
    val packages=catalog.rows("packages")
    val pkg=packages.find {it.text("id")==selection} ?: packages.firstOrNull() ?: JSONObject()
    val commands=pkg.rows("commands")
    val values=remember(pkg) {mutableStateMapOf<String,String>().apply {
        pkg.rows("fields").forEach { put(it.text("id"),it.text("value")) }
    }}
    fun key(c:JSONObject)=c.text("export")+"."+c.text("id")
    var command by remember(pkg.text("id")) {mutableStateOf(commands.firstOrNull()?.let {key(it)}.orEmpty())}
    val operation=commands.firstOrNull{key(it)==command} ?: JSONObject()
    val rows=catalog.rows(operation.text("on"))
    var target by remember(command,pkg.text("id")) {mutableStateOf(rows.firstOrNull()?.text("id").orEmpty())}
    var args by remember(command,pkg.text("id")) {mutableStateOf("")}
    val permissions=pkg.strings("permissions").joinToString("\n")
    fun run(action:String,uri:android.net.Uri?=null) {
        if(busy || m.locked)return
        busy=true
        val profile=m.profile
        scope.launch {
            var file:File?=null
            try {
                val v=JSONObject().put("id",pkg.text("id")).put("command",operation.text("id")).put("export",operation.text("export")).put("target",target).put("args",args)
                if(uri!=null) {
                    val path=File.createTempFile("plugin",".zip",context.cacheDir)
                    file=path
                    copyModule(context,uri,path)
                    v.put("path",path.absolutePath)
                }
                if(action=="save"){
                    val settings=JSONObject()
                    pkg.rows("fields").forEach {field->
                        val id=field.text("id")
                        val text=values[id].orEmpty()
                        if(field.optBoolean("toggle")) settings.put(id,text.toBoolean()) else settings.put(id,text)
                    }
                    v.put("settings",settings.toString()).put("original",pkg.getJSONObject("settings").toString())
                }
                if(m.profile!=profile || m.locked)return@launch
                catalog=m.send(native("plugin").put("command",action).put("values",v),profile)
                if(action=="install") selection=catalog.rows("packages").last().text("id")
                if(action=="remove")selection=""
                if(action!="list")m.refresh()
                status=mapOf("run" to "実行しました","save" to "保存しました","install" to "追加しました","remove" to "削除しました")[action].orEmpty()
            }catch(e:Exception){status=e.message.orEmpty()}finally{file?.delete();busy=false}
        }
    }
    val picker=rememberLauncherForActivityResult(OpenDocument()) {uri-> if(uri!=null)run("install",uri)}
    LaunchedEffect(m.profile) {run("list")}
    if(confirm.isNotBlank()) AlertDialog(onDismissRequest={confirm=""},title={Text(when(confirm){"run"->"この操作に権限を許可しますか？";"enable"->"この端末で連携を許可しますか？";else->"プラグインと設定を削除しますか？"})},
        text={Text(pkg.text("name")+"\n"+permissions)},confirmButton={Button(onClick={run(confirm);confirm=""}) {Text(when(confirm){"run"->"今回だけ許可";"enable"->"有効にする";else->"削除"})}},
        dismissButton={TextButton(onClick={confirm=""}) {Text("キャンセル")}})
    Column(verticalArrangement=Arrangement.spacedBy(6.dp)) {
        Text(if(folders)"プラグインフォルダー" else "プラグイン",style=MaterialTheme.typography.titleMedium)
        ValuePicker("プラグイン",pkg.text("id"),packages.map {it.text("id") to it.text("name")}){selection=it}
        Text(pkg.text("folder")+"　"+pkg.text("version"))
        Text(pkg.text("description"))
        Text(permissions,style=MaterialTheme.typography.bodySmall)
        if(folders) {
            Text("plugin.toml と Wasm ファイルが入ったフォルダーを ZIP に圧縮して選択してください。プロファイルごとに端末内にコピーします。")
            Button(onClick={picker.launch(arrayOf("application/zip","application/x-zip-compressed"))},enabled=!busy){Text("ZIP を選択")}
            if(pkg.text("id")!="bundled")TextButton(onClick={confirm="remove"},enabled=!busy){Text("削除")}
        }else{
            Row(verticalAlignment=Alignment.CenterVertically){
                Text("一覧の列・詳細・ツールを有効にする",Modifier.weight(1f))
                Switch(pkg.optBoolean("enabled"),{if(it)confirm="enable" else run("disable")},enabled=!busy && pkg.has("id"))
            }
            Text("表示用の列とフィールドは読み取り専用です。タスクとワークスペースの詳細からコマンドを実行できます。",style=MaterialTheme.typography.bodySmall)
            val fields=pkg.rows("fields")
            fields.forEach { field->
                val id=field.text("id")
                val name=field.text("name")
                val value=values[id].orEmpty()
                val options=field.strings("options")
                if(field.optBoolean("toggle")) Row(verticalAlignment=Alignment.CenterVertically){
                    Text(name,Modifier.weight(1f));Switch(value.toBoolean(),{values[id]=it.toString()})
                }else if(options.isNotEmpty())ValuePicker(name,value,options.map {it to it}) {values[id]=it}
                else OutlinedTextField(value,{values[id]=it},label={Text(name)})
            }
            if(fields.isNotEmpty()) TextButton(onClick={run("save")},enabled=!busy){Text("設定を保存")}
            ValuePicker("操作",command,commands.map {key(it) to it.text("name")}) {command=it}
            ValuePicker(if(operation.text("on")=="workspace")"ワークスペース" else "タスク",target,rows.map {it.text("id") to it.text("name")}) {target=it}
            if(operation.text("export")=="tool"){
                Text(operation.text("input"))
                OutlinedTextField(args,{args=it},label={Text("引数の JSON（空欄で選択タスク）")})
            }
            Button(onClick={confirm="run"},enabled=!busy && command.isNotEmpty() && (target.isNotEmpty() || (operation.text("export")=="tool" && args.isNotBlank()))){Text("権限を確認して実行")}
        }
        if(busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        Text(status)
        val output=catalog.text("output")
        if(output.isNotEmpty()) {
            SelectionContainer {Text(output)}
            Button(onClick={
                context.getSystemService(android.content.ClipboardManager::class.java).setPrimaryClip(android.content.ClipData.newPlainText("Malakt",output))
                status="コピーしました"
            }){Text("コピー")}
        }
    }
}

suspend fun copyModule(context:android.content.Context,uri:android.net.Uri,path:File) {
    withContext(Dispatchers.IO) {
        context.contentResolver.openInputStream(uri)!!.use { input->
            path.outputStream().use {out->
                val buffer=ByteArray(32768)
                var total=0
                while(true){
                    val n=input.read(buffer)
                    if(n<0)break
                    total+=n
                    require(total<=12*1024*1024) {"ファイルが大きすぎます"}
                    out.write(buffer,0,n)
                }
            }
        }
    }
}

@Composable
fun PluginDetails(m:Mobile,source:JSONObject,pkg:JSONObject){
    val context=LocalContext.current
    val scope=rememberCoroutineScope()
    var action by remember(pkg){mutableStateOf<JSONObject?>(null)}
    var busy by remember(pkg){mutableStateOf(false)}
    var output by remember(pkg){mutableStateOf("")}
    var note by remember(pkg){mutableStateOf("")}
    Column {
        Text(pkg.text("name"),style=MaterialTheme.typography.titleMedium)
        pkg.rows("fields").forEach { field->
            Text(field.text("name"),style=MaterialTheme.typography.labelMedium)
            SelectionContainer { Text(field.text("markdown")) }
        }
        pkg.rows("actions").forEach { cmd->
            OutlinedButton(onClick={action=cmd},enabled=!busy && !m.busy){Text(cmd.text("name"))}
        }
        if(note.isNotEmpty())Text(note)
        if(output.isNotEmpty()){
            SelectionContainer {Text(output)}
            TextButton(onClick={
                context.getSystemService(android.content.ClipboardManager::class.java).setPrimaryClip(android.content.ClipData.newPlainText("Malakt",output))
                note="コピーしました"
            }){Text("コピー")}
        }
    }
    action?.let {cmd->
        AlertDialog(onDismissRequest={action=null},title={Text("保存済みの内容で実行しますか？")},
            text={Text(pkg.strings("permissions").joinToString("\n"))},
            confirmButton={Button(onClick={
                action=null
                busy=true
                val target=m.profile
                val args=JSONObject().put("id",pkg.text("id")).put("target",source.text("id")).put("command",cmd.text("id")).put("export","command")
                scope.launch {
                    try{
                        if(m.locked || target!=m.profile)return@launch
                        val reply=m.send(native("plugin").put("command","run").put("values",args),target)
                        if(m.locked || target!=m.profile)return@launch
                        note=reply.text("notice").ifEmpty {"実行しました"}
                        output=reply.text("copy")
                        m.refresh()
                    }catch(e:Exception){note=e.message.orEmpty()}finally{busy=false}
                }
            }){Text(cmd.text("name"))}},dismissButton={TextButton(onClick={action=null}){Text("キャンセル")}})
    }
}
