package app.malakt.mobile

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
fun ServiceChoice(options:List<JSONObject>,row:JSONObject,select:(JSONObject)->Unit) {
    ModelPicker(row.text("id"),options,services=true){id->options.firstOrNull { it.text("id")==id }?.let(select)}
}

private fun groupName(row:JSONObject,services:Boolean):String {
    val name=row.text("group")
    return if(services && name=="サブスクリプション")"サブスク" else name
}

fun modelGroups(rows:List<JSONObject>,query:String,services:Boolean=false) = rows.filter {
    val search=query.trim()
    it.text("id").contains(search,true) || it.text("name").contains(search,true) ||
        (services && (it.text("group").contains(search,true) || groupName(it,true).contains(search,true)))
}.groupBy { groupName(it,services) }

@Composable
fun ModelPicker(current:String,rows:List<JSONObject>,services:Boolean=false,allowCustom:Boolean=false,titleLabel:String="",compact:Boolean=false,onOpen:()->Unit={},select:(String)->Unit) {
    val label=titleLabel.ifEmpty {if(services)"サービス" else "モデル"}
    var open by remember { mutableStateOf(false) }
    var custom by remember {mutableStateOf(false)}
    var query by remember {mutableStateOf("")}
    val title=rows.firstOrNull{it.text("id")==current}?.text("name") ?: current
    if(compact) TextButton(onClick={query="";custom=false;open=true;onOpen()}){Text(title.ifEmpty {label}+" ⌄",maxLines=1,overflow=TextOverflow.Ellipsis)}
    else OutlinedButton(onClick={query="";custom=false;open=true},modifier=Modifier.fillMaxWidth().testTag(if(services)"ai-service-picker" else "ai-model-picker")) {
        Text(label,Modifier.padding(end=12.dp))
        Text(title.ifEmpty {label+"を選択"},Modifier.weight(1f),maxLines=2,overflow=TextOverflow.Ellipsis)
        Text("⌄")
    }
    if(open) AlertDialog(onDismissRequest={open=false},title={Text(if(custom)"モデル名を入力" else label+"を選択")},
        text={
            Column {
                OutlinedTextField(query,{query=it},label={Text(if(custom)"モデル名" else label+"を検索")},singleLine=true,modifier=Modifier.testTag("choice-query"))
                val groups=modelGroups(rows,query,services)
                if(!custom) key(query) { LazyColumn(Modifier.fillMaxWidth().heightIn(max=340.dp).testTag("choice-list")) {
                    if(groups.isEmpty())item {Text("一致する候補がありません",Modifier.padding(vertical=12.dp))}
                    groups.forEach { (name,entries) ->
                        item { Text(name,style=MaterialTheme.typography.labelLarge,color=MaterialTheme.colorScheme.primary,modifier=Modifier.padding(vertical=12.dp)) }
                        items(entries,key={it.text("id")}) { item ->
                            val id=item.text("id")
                            Row(Modifier.fillMaxWidth().clickable {select(id);open=false}.padding(start=if(services)16.dp else 0.dp,top=10.dp,bottom=10.dp)) {
                                Column(Modifier.weight(1f)) {
                                    Text(item.text("name"))
                                    if(!services && id!=item.text("name"))Text(id,style=MaterialTheme.typography.bodySmall)
                                }
                                if(id==current) Text("✓")
                            }
                        }
                    }
                } }
            }
        },confirmButton={
            if(custom) Button(onClick={select(query.trim());open=false},enabled=query.isNotBlank()) {Text("選択")}
            else if(allowCustom) TextButton(onClick={if(query.isEmpty())query=current;custom=true}) {Text("モデル名を入力")}
        },dismissButton={TextButton(onClick={open=false}){Text("閉じる")}})
}

@Composable
fun ProviderModels(m:Mobile,connection:Connection,row:JSONObject,signed:Boolean,automatic:Boolean,change:(Connection)->Unit) {
    val scope=rememberCoroutineScope()
    val id=row.text("id")
    val kind=row.text("kind")
    val target=m.profile
    val live by rememberUpdatedState(connection)
    val canSelect by rememberUpdatedState(automatic)
    val authenticated by rememberUpdatedState(signed)
    var picked by remember {mutableStateOf(false)}
    var fetched by remember {mutableStateOf(emptyList<JSONObject>())}
    var note by remember {mutableStateOf("")}
    var checking by remember {mutableStateOf(false)}
    val canFetch=when {
        connection.plan -> signed
        kind=="local" || kind=="custom" -> connection.endpoint.isNotBlank()
        else -> id.startsWith("opencode") || connection.token.isNotBlank()
    }
    suspend fun fetch() {
        if(checking || !canFetch)return
        checking=true
        try {
            val reply=m.send(native("models").put("values",connection.json().put("provider",id)),target)
            if(!m.locked && m.profile==target && live.endpoint==connection.endpoint && live.token==connection.token && signed==authenticated) {
                fetched=reply.rows("models")
                m.modelCache["$target.$id."+connection.endpoint]=fetched
                if(canSelect && !picked && live.model==row.text("model") && live.model==connection.model &&
                    fetched.isNotEmpty() && fetched.none{it.text("id")==live.model})change(live.copy(model=fetched.first().text("id")))
                note=""
            }
        }catch(e:CancellationException){throw e}
        catch(e:Exception) {
            if(live==connection && m.profile==target)note="一覧を取得できませんでした。候補から選ぶか、もう一度取得してください。"
        }finally{checking=false}
    }
    LaunchedEffect(id,connection.endpoint,connection.token,signed,target) {
        fetched=emptyList()
        note=""
        if(connection.plan && signed)fetch()
    }
    val rows=fetched.ifEmpty {row.rows("models")}.toMutableList()
    if(connection.model.isNotEmpty() && rows.none {it.text("id")==connection.model}) {
        rows.add(JSONObject().put("id",connection.model).put("name",connection.model).put("group","現在のモデル"))
    }
    ModelPicker(connection.model,rows,allowCustom=kind=="custom") {picked=true;change(connection.copy(model=it))}
    if(canFetch) TextButton(onClick={scope.launch{fetch()}},enabled=!checking){
        Text(when{
            checking -> "取得中…"
            note.isNotEmpty() -> "もう一度取得"
            fetched.isEmpty() -> "モデル一覧を取得"
            else -> "モデル一覧を更新"
        })
    }
    if(fetched.isNotEmpty() && connection.plan && fetched.none{it.text("id")==connection.model}) {
        Text("現在のモデルは取得した一覧にありません。モデルを選び直してください。",style=MaterialTheme.typography.bodySmall,color=MaterialTheme.colorScheme.error)
    }
    if(note.isNotEmpty())Text(note,style=MaterialTheme.typography.bodySmall)
    if(connection.plan && !signed)Text("サインインすると、プランで利用できるモデルを取得します。",style=MaterialTheme.typography.bodySmall)
}
