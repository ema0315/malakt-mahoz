package app.malakt.mobile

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

val defaultKeys=linkedMapOf("新しいウィンドウ" to "n","設定" to ",","戻る" to "[","進む" to "]","タスク" to "1","bot" to "2",
    "同期" to "3","その他" to "4","ターミナル" to "t","ペインを追加" to "d","次のペイン" to "j","ペインを閉じる" to "w")

@Composable
fun BindingSettings(m:Mobile,panes:Boolean){
    Column {
        Text("外付けキーボードの Ctrl と組み合わせるキー")
        defaultKeys.keys.filterIndexed {index,_->(index>=9)==panes}.forEach { name->
            val keys="abcdefghijklmnopqrstuvwxyz0123456789,./[];-=".map {it.toString()}.filter { key->
                defaultKeys.keys.none {it!=name && m.keyText(it)==key}
            }
            ValuePicker(name,m.keyText(name),keys.map {it to "Ctrl + "+it.uppercase()}){m.bind(name,it)}
        }
        TextButton(onClick={m.bind("","")}) {Text("すべて標準に戻す")}
    }
}

private class Pane {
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
    val panes=remember(m.profile,m.active){mutableStateListOf(Pane())}
    var index by remember(panes){mutableIntStateOf(0)}
    var busy by remember {mutableStateOf(false)}
    var split by remember {mutableStateOf(false)}
    val pane=panes[index]
    val scope=rememberCoroutineScope()
    val jobs=m.home.optJSONObject("jobs") ?: JSONObject()
    val face=m.home.optJSONObject("appearance")?.text("font.mono").orEmpty()
    val font=if(face.isEmpty())FontFamily.Monospace else FontFamily(android.graphics.Typeface.create(face,0))
    fun run(command:String){
        val line=command.trim()
        if(m.locked || busy || line.isEmpty())return
        pane.input=""
        if(line=="clear"){pane.output="";return}
        pane.history=(pane.history.filter {it!=line}+line).takeLast(24)
        val profile=m.profile
        busy=true
        scope.launch {
            try{
                val result=m.send(native("console").put("line",line),profile)
                if(m.locked || m.profile!=profile)return@launch
                pane.output=(pane.output+"\n$ "+line+"\n"+result.text("output")).takeLast(80000)
                if(result.optBoolean("changed"))m.refresh()
                if(result.text("created").isNotEmpty() && m.home.optBoolean("arrange"))m.organize(result.text("created"),false,profile)
            }catch(e:Exception){pane.output+="\n"+e.message.orEmpty()}finally{busy=false}
        }
    }
    fun activate(action:String){
        if(busy)return
        when(action){
            "ペインを追加" -> if(panes.size<6){panes.add(Pane());index=panes.lastIndex}
            "次のペイン" -> index=(index+1)%panes.size
            "ペインを閉じる" -> if(panes.size>1){panes.removeAt(index);index=0}
        }
    }
    LaunchedEffect(m.paneAction){activate(m.paneAction);m.paneAction=""}
    Column(Modifier.fillMaxSize().padding(12.dp).imePadding(),verticalArrangement=Arrangement.spacedBy(6.dp)){
        Text("端末内のプロファイルを操作します。OS のシェルや外部プログラムは実行できません。",style=MaterialTheme.typography.bodySmall)
        if(split && panes.size>1)Output(panes[(index+1)%panes.size],Modifier.weight(1f).fillMaxWidth(),font)
        Output(pane,Modifier.weight(1f).fillMaxWidth(),font)
        Row(Modifier.horizontalScroll(rememberScrollState())){
            TextButton(onClick={activate("ペインを追加")},enabled=panes.size<6){Text("＋")}
            TextButton(onClick={activate("次のペイン")}){Text("ペイン "+(index+1)+" / "+panes.size)}
            TextButton(onClick={split=!split},enabled=panes.size>1){Text(if(split)"単一" else "分割")}
            TextButton(onClick={activate("ペインを閉じる")},enabled=panes.size>1){Text("閉じる")}
        }
        Row(Modifier.horizontalScroll(rememberScrollState())){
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
