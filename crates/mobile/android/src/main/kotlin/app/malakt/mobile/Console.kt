package app.malakt.mobile

import androidx.lifecycle.viewModelScope

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.json.JSONObject
import androidx.compose.ui.platform.LocalContext
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import java.io.File

val defaultKeys=linkedMapOf("新しいウィンドウ" to "n","設定" to ",","戻る" to "[","進む" to "]","タスク" to "1","bot" to "2",
    "同期" to "3","その他" to "4","ターミナル" to "t",
    "前のウィンドウ" to "u","次のウィンドウ" to "i","ウィンドウを複製" to "y","ウィンドウを閉じる" to "k",
    "前のペイン" to "h","分割を切り替え" to "g","ペインを追加" to "d","次のペイン" to "j","ペインを閉じる" to "w")

@Composable
fun BindingSettings(m:Mobile,panes:Boolean){
    Column {
        Text("外付けキーボードの Ctrl と組み合わせるキー")
        defaultKeys.keys.filterIndexed {index,_->(index>=13)==panes}.forEach { name->
            val keys="abcdefghijklmnopqrstuvwxyz0123456789,./[];-=".map {it.toString()}.filter { key->
                defaultKeys.keys.none {it!=name && m.keyText(it)==key}
            }
            ValuePicker(name,m.keyText(name),keys.map {it to "Ctrl + "+it.uppercase()}){m.bind(name,it)}
        }
        TextButton(onClick={m.bind("","")}) {Text("すべて標準に戻す")}
    }
}

class TerminalSession {
    val panes=mutableStateListOf(Pane())
    val index=mutableIntStateOf(0)
    val busy=mutableStateOf(false)
    val split=mutableStateOf(false)
}

class Pane {
    var input by mutableStateOf("")
    var output by mutableStateOf("help でコマンドを表示します。")
    var history by mutableStateOf(listOf<String>())
}

@Composable
private fun Output(pane:Pane,modifier:Modifier,font:FontFamily){
    val scroll=rememberScrollState()
    LaunchedEffect(pane.output){scroll.scrollTo(scroll.maxValue)}
    Surface(modifier,shape=MaterialTheme.shapes.large,tonalElevation=4.dp) {
        SelectionContainer { Text(pane.output,Modifier.padding(10.dp).verticalScroll(scroll),fontFamily=font,style=MaterialTheme.typography.bodySmall) }
    }
}

@Composable
fun ConsoleScreen(m:Mobile){
    val session=m.windows[m.active].terminal
    val panes=session.panes
    var index by session.index
    var busy by session.busy
    var split by session.split
    val pane=panes[index]
    val scope=m.viewModelScope
    val jobs=m.home.optJSONObject("jobs") ?: JSONObject()
    val font=m.monoFont()
    var programs by remember(panes){mutableStateOf(false)}
    var ticket by remember(panes,m.profile){mutableStateOf(false)}
    if(ticket && !m.locked)TicketReport(m){ticket=false}
    var proposal by remember(panes){mutableStateOf("")}
    fun run(command:String,approved:Boolean=false){
        val line=command.trim()
        if(m.locked || busy || line.isEmpty())return
        val shell=line.startsWith("sh ")
        if(shell && !approved){proposal=line;return}
        pane.input=""
        if(line=="clear"){pane.output="";return}
        pane.history=pane.history.filter {it!=line}+line
        val profile=m.profile
        busy=true
        scope.launch {
            try{
                val result=m.send(if(shell)native("shell").put("line",line.removePrefix("sh ")) else native("console").put("line",line),profile)
                if(m.locked || m.profile!=profile)return@launch
                pane.output+="\n$ "+line+"\n"+result.text("output")
                if(result.optBoolean("changed"))m.refresh()
                if(result.text("created").isNotEmpty() && m.home.optBoolean("arrange"))m.organize(result.text("created"),false,profile)
            }catch(e:Exception){pane.output+="\n"+e.message.orEmpty()}finally{busy=false}
        }
    }
    fun activate(action:String){
        if(busy)return
        when(action){
            "ペインを追加" -> if(panes.size<6){panes.add(Pane());index=panes.lastIndex}
            "前のペイン" -> index=(index+panes.size-1)%panes.size
            "分割を切り替え" -> if(panes.size>1)split=!split
            "次のペイン" -> index=(index+1)%panes.size
            "ペインを閉じる" -> if(panes.size>1){panes.removeAt(index);index=0}
        }
    }
    if(programs) Programs(m,{programs=false}){pane.input="run "+it.text("id")+" ";programs=false}
    if(proposal.isNotEmpty()) AlertDialog(onDismissRequest={proposal=""},title={Text("Android のシェルで実行しますか？")},
        text={Column(Modifier.verticalScroll(rememberScrollState())){
            Text("アプリと同じ権限で全プロファイルのファイルにアクセスでき、通信や削除も可能です。信頼できるコマンドだけを実行してください。")
            Text(proposal,fontFamily=font)
        }},confirmButton={Button(onClick={run(proposal,true);proposal=""}){Text("今回だけ実行")}},
        dismissButton={TextButton(onClick={proposal=""}){Text("キャンセル")}})
    LaunchedEffect(m.paneAction){activate(m.paneAction);m.paneAction=""}
    Column(Modifier.fillMaxSize().padding(12.dp).imePadding(),verticalArrangement=Arrangement.spacedBy(6.dp)){
        Text("run 名前 で Wasm、sh コマンド で Android のシェルを実行します。",style=MaterialTheme.typography.bodySmall)
        if(split && panes.size>1)Output(panes[(index+1)%panes.size],Modifier.weight(1f).fillMaxWidth(),font)
        Output(pane,Modifier.weight(1f).fillMaxWidth(),font)
        Row(Modifier.horizontalScroll(rememberScrollState())){
            TextButton(onClick={activate("ペインを追加")},enabled=panes.size<6){Text("＋")}
            TextButton(onClick={activate("前のペイン")},enabled=panes.size>1){Text("前へ")}
            TextButton(onClick={activate("次のペイン")}){Text("ペイン "+(index+1)+" / "+panes.size)}
            TextButton(onClick={split=!split},enabled=panes.size>1){Text(if(split)"単一" else "分割")}
            TextButton(onClick={activate("ペインを閉じる")},enabled=panes.size>1){Text("閉じる")}
        }
        Row(Modifier.horizontalScroll(rememberScrollState())){
            TextButton(onClick={programs=true},enabled=!busy){Text("外部コマンド")}
            TextButton(onClick={ticket=true},enabled=!busy){Text("完了チケット")}
            listOf("help","tasks","spaces","people","files","usage","tools","clear").forEach {line->
                TextButton(onClick={run(line)},enabled=!busy){Text(line)}
            }
            listOf("shell","usage").forEach {key->
                if(jobs.text(key).isNotEmpty())TextButton(onClick={pane.input=jobs.text(key)}){Text(if(key=="shell")"AI のコマンドを入力" else "使用量のコマンドを入力")}
            }
            pane.history.reversed().forEach {item->TextButton(onClick={pane.input=item}){Text(item.take(40))}}
        }
        Row{
            OutlinedTextField(pane.input,{pane.input=it},label={Text("コマンド")},singleLine=true,modifier=Modifier.weight(1f),enabled=!busy,
                keyboardOptions=KeyboardOptions(imeAction=ImeAction.Send),keyboardActions=KeyboardActions(onSend={run(pane.input)}))
            Button(onClick={run(pane.input)},enabled=!busy){Text("実行")}
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TicketReport(m:Mobile,close:()->Unit){
    val profile=remember {m.profile}
    val scope=rememberCoroutineScope()
    var secret by remember {mutableStateOf("")}
    var stamp by remember {mutableStateOf("")}
    var taskTitle by remember {mutableStateOf("")}
    var report by remember {mutableStateOf("")}
    var note by remember {mutableStateOf("")}
    var sending by remember {mutableStateOf(false)}
    DisposableEffect(m){
        m.sensitive=true
        onDispose {m.sensitive=false}
    }
    fun submit(){
        if(sending || m.locked || profile!=m.profile)return
        val confirm=stamp.isNotEmpty()
        val request=native("ticket").put("secret",secret)
        if(confirm)request.put("expected",stamp).put("body",report)
        sending=true
        note=""
        scope.launch {
            try{
                val response=m.send(request,profile)
                if(m.locked || profile!=m.profile)return@launch
                if(confirm){
                    secret=""
                    report=""
                    m.message="完了報告を確認しました"
                    m.refresh()
                    close()
                }else{
                    taskTitle=response.text("title")+"\n"+response.text("scope")
                    stamp=response.text("stamp")
                }
            }catch(e:Exception){
                stamp=""
                note=e.message.orEmpty()
            }finally{sending=false}
        }
    }
    ModalBottomSheet(onDismissRequest={if(!sending)close()}){
        Column(Modifier.fillMaxWidth().imePadding().verticalScroll(rememberScrollState()).padding(18.dp),verticalArrangement=Arrangement.spacedBy(10.dp)){
            Text("完了チケット",style=MaterialTheme.typography.titleLarge)
            if(stamp.isEmpty()){
                Text("発行元のプロファイルで、チケットを使って完了を報告します。")
                OutlinedTextField(secret,{secret=it},label={Text("チケット")},singleLine=true,enabled=!sending,modifier=Modifier.fillMaxWidth(),
                    keyboardOptions=KeyboardOptions(keyboardType=androidx.compose.ui.text.input.KeyboardType.Password),
                    visualTransformation=androidx.compose.ui.text.input.PasswordVisualTransformation())
                Button(onClick={submit()},enabled=!sending && secret.isNotBlank()){Text("対象を確認")}
            }else{
                Text("完了を報告するタスク")
                Text(taskTitle)
                OutlinedTextField(report,{report=it},label={Text("完了報告")},enabled=!sending,modifier=Modifier.fillMaxWidth(),minLines=2,maxLines=5)
                Button(onClick={submit()},enabled=!sending && report.isNotBlank()){Text("完了を報告")}
                TextButton(onClick={stamp="";secret="";report=""},enabled=!sending){Text("チケットを変更")}
            }
            if(note.isNotEmpty())Text(note)
            TextButton(onClick=close,enabled=!sending){Text("閉じる")}
        }
    }
}

@Composable
fun Programs(m:Mobile,close:()->Unit,agent:Boolean=false,choose:(JSONObject)->Unit){
    val context=LocalContext.current
    val scope=rememberCoroutineScope()
    var items by remember {mutableStateOf(emptyList<JSONObject>())}
    var name by remember {mutableStateOf("")}
    var note by remember {mutableStateOf("")}
    var removal by remember {mutableStateOf<JSONObject?>(null)}
    var busy by remember {mutableStateOf(false)}
    fun run(action:String,uri:android.net.Uri?=null,row:JSONObject?=null) {
        if(m.locked || busy)return
        busy=true
        val target=m.profile
        val id=row?.text("id") ?: name
        scope.launch {
            var file:File?=null
            try{
                if(uri!=null) {
                    val path=File.createTempFile("command",".wasm",context.cacheDir)
                    file=path
                    copyModule(context,uri,path)
                }
                if(m.locked || m.profile!=target)return@launch
                val request=native("program").put("command",action).put("name",id).put("path",file?.absolutePath ?: row?.text("hash").orEmpty())
                items=m.send(request,target).rows("items")
                if(action=="install")name=""
                note=mapOf("install" to "追加しました","remove" to "削除しました")[action].orEmpty()
            }catch(e:Exception){note=e.message.orEmpty()}finally{file?.delete();busy=false}
        }
    }
    val picker=rememberLauncherForActivityResult(OpenDocument()){if(it!=null)run("install",it)}
    LaunchedEffect(m.profile){run("list")}
    AlertDialog(onDismissRequest=close,title={Text(if(agent)"ACP エージェント" else "外部コマンド")},text={
        Column(Modifier.verticalScroll(rememberScrollState())){
            Text("WASI Preview 1 の .wasm を登録できます。引数と標準入力だけを渡し、ファイルや通信へのアクセスは許可しません。")
            Text(if(agent)"ACP v1 の標準入出力に対応したファイルを追加し、登録名をタップして選択します。" else "例　tasks | run 名前")
            items.forEach {row->
                Row {
                    TextButton(onClick={choose(row)},enabled=!busy,modifier=Modifier.weight(1f)){Text(row.text("id"))}
                    TextButton(onClick={removal=row},enabled=!busy){Text("削除")}
                }
            }
            OutlinedTextField(name,{name=it},label={Text("名前（半角英数字、-、_）")},singleLine=true)
            Button(onClick={picker.launch(arrayOf("*/*"))},enabled=!busy && name.isNotBlank()){Text("Wasm ファイルを選択")}
            if(note.isNotEmpty())Text(note)
        }
    },confirmButton={TextButton(onClick=close){Text("閉じる")}})
    removal?.let {row->
        AlertDialog(onDismissRequest={removal=null},title={Text(row.text("id")+" を削除しますか？")},
            confirmButton={Button(onClick={run("remove",row=row);removal=null}){Text("削除")}},
            dismissButton={TextButton(onClick={removal=null}){Text("キャンセル")}})
    }
}

@Composable
fun ChatCommands(m:Mobile){
    val jobs=m.home.optJSONObject("jobs") ?: return
    val keys=listOf("shell","usage").filter{jobs.text(it).isNotBlank()}
    if(keys.isEmpty())return
    var proposal by remember{mutableStateOf("")}
    var output by remember{mutableStateOf("")}
    var busy by remember{mutableStateOf(false)}
    val scope=rememberCoroutineScope()
    Column {
        keys.forEach {key->
            TextButton(onClick={proposal=jobs.text(key)},enabled=!busy && !m.busy){
                Text(if(key=="shell")"AI のコマンドを実行" else "使用量を確認")
            }
        }
        if(busy)LinearProgressIndicator()
        if(output.isNotEmpty()){
            SelectionContainer{Text(output,fontFamily=m.monoFont())}
            TextButton(onClick={m.editorValues["message"]=m.editorValues["message"].orEmpty()+"\n"+output}) { Text("メッセージに引用") }
        }
    }
    if(proposal.isNotEmpty()){
        val line=proposal.trim()
        val shell=line.startsWith("sh ")
        val pipe=shell || line.startsWith("run ")
        AlertDialog(onDismissRequest={proposal=""},title={Text("端末で実行しますか？")},text={
            Column(Modifier.verticalScroll(rememberScrollState())){
                Text(line,fontFamily=m.monoFont())
                if(pipe) Text("入力中のメッセージを標準入力に渡します。")
                Text(if(shell)"アプリと同じ権限で全プロファイルのファイルにアクセスでき、通信や削除も可能です。" else "このプロファイルのデータが変更される場合があります。")
            }
        },confirmButton={Button(onClick={
            val target=m.profile
            val input=if(pipe)m.editorValues["message"].orEmpty() else ""
            busy=true
            proposal=""
            scope.launch {
                try{
                    if(m.locked || target!=m.profile)return@launch
                    val request=native(if(shell)"shell" else "console").put("line",if(shell)line.removePrefix("sh ") else line).put("input",input)
                    val result=m.send(request,target)
                    if(m.locked || target!=m.profile)return@launch
                    output=result.text("output")
                    if(result.optBoolean("changed"))m.refresh()
                    if(result.text("created").isNotEmpty() && m.home.optBoolean("arrange")) {
                        m.organize(result.text("created"),false,target)
                    }
                }catch(e:Exception){output=e.message.orEmpty()}finally{busy=false}
            }
        }){Text("今回だけ実行")}},dismissButton={TextButton(onClick={proposal=""}){Text("キャンセル")}})
    }
}
