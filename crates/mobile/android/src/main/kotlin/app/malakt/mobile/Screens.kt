@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
package app.malakt.mobile

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.*
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.input.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.delay
import org.json.JSONObject

val titles = mapOf("tasks" to "タスク","bots" to "bot","sync" to "端末間同期","more" to "その他")
private val icons = listOf(Icons.AutoMirrored.Filled.List,Icons.Default.AccountBox,Icons.Default.Refresh,Icons.Default.MoreVert)
private val status = mapOf("needs_action" to "未着手","in_process" to "進行中","completed" to "完了","cancelled" to "中止")
private val scopes = mapOf("tasks" to "ワークスペースとタスク","bots" to "bot のみ","profile" to "両方（このプロファイル）","work" to "仕事一式（添付を含む）","bot_details" to "bot・記憶・会話の装飾")
private val fields = mapOf("name" to "名前","instructions" to "指示","memory" to "記憶","design" to "会話の装飾","title" to "タイトル","status" to "状態","description" to "説明","due" to "期限","workspace" to "ワークスペース","parent" to "親","start" to "開始日","priority" to "優先度","percent" to "進捗","parent_task" to "親タスク","links" to "副所属","categories" to "カテゴリ","urls" to "リンク","estimate" to "見積もり","time_basis" to "時間の基準","repeat" to "繰り返し","comment" to "コメント","task_ref" to "関連タスク","posted" to "作成時刻","comment_type" to "種類・返信先","pinned" to "ピン留め","resolved" to "解決済み","filename" to "添付名","bytes" to "添付内容","format" to "形式","body" to "本文","assets" to "素材")
private val botColors = mapOf("red" to Color(0xffdf3a43),"orange" to Color(0xffff9044),"yellow" to Color(0xffe0bc13),"green" to Color(0xff38ad57),
    "teal" to Color(0xff1ba698),"blue" to Color(0xff297ae8),"purple" to Color(0xff974bcd),"pink" to Color(0xffde427f))
private val accent = Color(0xffff9849)
private val ink = Color(0xff19253d)

@Composable
fun Dashboard(m: Mobile) {
    val dark = when (m.home.text("theme")) {
        "dark" -> true
        "light" -> false
        else -> isSystemInDarkTheme()
    }
    val colors = if (dark) darkColorScheme(primary=Color(0xffffb37c),background=Color(0xff101623),
        surface=Color(0xff1c2535),secondaryContainer=Color(0xff71401a),onSecondaryContainer=Color.White)
    else lightColorScheme(primary=Color(0xff9c4100),background=Color(0xfff3f5f9),
        surface=Color.White,onSurface=ink,secondaryContainer=Color(0xffffe3cc),onSecondaryContainer=ink)
    val look=m.home.optJSONObject("appearance") ?: JSONObject()
    val palette=colors.copy(primary=look.color("accent",colors.primary),background=look.color(if(dark)"dark" else "light",colors.background))
    val host=LocalContext.current as Main
    val appName=if(look.text("app.name_hidden")=="1")"" else look.text("app.name").ifBlank{"Malakt Mahoz"}
    val label=if(m.locked)"Malakt Mahoz" else (look.text("app.icon")+" "+appName).trim()
    LaunchedEffect(label){
        host.title=label
        host.setTaskDescription(android.app.ActivityManager.TaskDescription(label))
    }
    val family=look.text("font.family")
    val font=when{
        family.isNotBlank()->FontFamily(android.graphics.Typeface.create(family,0))
        look.optBoolean("mono")->FontFamily.Monospace
        else -> FontFamily.Default
    }
    val original=MaterialTheme.typography
    val typography=original.copy(bodyLarge=original.bodyLarge.copy(fontFamily=font),bodyMedium=original.bodyMedium.copy(fontFamily=font),
        bodySmall=original.bodySmall.copy(fontFamily=font),titleMedium=original.titleMedium.copy(fontFamily=font),titleLarge=original.titleLarge.copy(fontFamily=font),
        labelLarge=original.labelLarge.copy(fontFamily=font),labelMedium=original.labelMedium.copy(fontFamily=font),labelSmall=original.labelSmall.copy(fontFamily=font),
        titleSmall=original.titleSmall.copy(fontFamily=font),headlineSmall=original.headlineSmall.copy(fontFamily=font),headlineMedium=original.headlineMedium.copy(fontFamily=font),
        headlineLarge=original.headlineLarge.copy(fontFamily=font),displaySmall=original.displaySmall.copy(fontFamily=font),displayMedium=original.displayMedium.copy(fontFamily=font),
        displayLarge=original.displayLarge.copy(fontFamily=font))
    MaterialTheme(colorScheme=palette,typography=typography) {
        val zoom=(look.text("text.zoom").toFloatOrNull() ?: 100f).coerceIn(50f,200f)/100f
        if(m.locked) {
            Surface(Modifier.fillMaxSize()) {
                Column(Modifier.safeDrawingPadding().padding(32.dp),horizontalAlignment=Alignment.CenterHorizontally) {
                    Spacer(Modifier.weight(1f))
                    Icon(Icons.Default.Lock,null,Modifier.size(52.dp))
                    Text("ロックされています",style=MaterialTheme.typography.headlineSmall)
                    Spacer(Modifier.weight(1f))
                    Button(onClick={host.authenticate(null)},modifier=Modifier.fillMaxWidth().testTag("unlock")) {Text("ロックを解除")}
                    if(m.error.isNotBlank()) Text("端末の画面ロックを確認してください。")
                }
            }
            return@MaterialTheme
        }
        val system=androidx.compose.ui.platform.LocalDensity.current
        CompositionLocalProvider(androidx.compose.ui.platform.LocalDensity provides Density(system.density,system.fontScale*zoom)) {
        BackHandler(m.form==null && (m.sidebar || m.phase.isNotEmpty() || m.windows[m.active].back.isNotEmpty())) {
            when {
                m.sidebar -> m.sidebar=false
                m.phase.isNotEmpty() -> m.cancel()
                else -> m.move(true)
            }
        }
        Scaffold(
            topBar = {
                TopAppBar(
                    title={ Text(m.page.ifEmpty { titles.getValue(m.tab) },fontWeight=FontWeight.Bold) },
                    navigationIcon={ IconButton(onClick={if(m.page!="") m.move(true) else m.sidebar=true}) {
                        if(m.page!="") Icon(Icons.AutoMirrored.Filled.ArrowBack,"戻る") else Icon(Icons.Default.Menu,"ウィンドウ")
                    } },
                    actions={ Profiles(m) },
                    colors=TopAppBarDefaults.topAppBarColors(containerColor=ink,titleContentColor=Color.White,
                        actionIconContentColor=Color.White,navigationIconContentColor=Color.White)
                )
            },
            floatingActionButton = {
                if (m.tab=="tasks" || m.tab=="bots") FloatingActionButton(
                    onClick={m.edit(if(m.tab=="tasks") "task" else "bot")},
                    containerColor=accent,contentColor=ink,modifier=Modifier.testTag("add")
                ) { Icon(Icons.Default.Add,titles.getValue(m.tab)+"を追加") }
            },
            bottomBar = {
                Column {
                    if(m.drafts.isNotEmpty()) LazyRow(contentPadding=PaddingValues(horizontal=12.dp)) {
                        items(m.drafts) { draft ->
                            TextButton(onClick={m.resumeDraft(draft)},enabled=!m.busy) {
                                Text("再開 · "+draft.label,Modifier.widthIn(max=258.dp),maxLines=1,overflow=TextOverflow.Ellipsis)
                            }
                        }
                    }
                    if(m.message.isNotEmpty()) Row(verticalAlignment=Alignment.CenterVertically) {
                        Text(m.message,Modifier.weight(1f).padding(8.dp))
                        TextButton(onClick={m.message=""}) {Text("案内を閉じる")}
                    }
                    NavigationBar {
                    titles.keys.forEachIndexed { i, id ->
                        NavigationBarItem(selected=m.tab==id,onClick={m.navigate(id)},
                            icon={ Icon(icons[i],null) },label={Text(titles.getValue(id))},modifier=Modifier.testTag(id))
                    }
                }
            }
            }
        ) { insets ->
            Box(Modifier.fillMaxSize().padding(insets).imePadding().pointerInput(m.tab,m.page,m.phase) {
                var distance=0f
                detectHorizontalDragGestures(onDragStart={distance=0f},onDragEnd={
                    if(m.phase.isEmpty() && kotlin.math.abs(distance)>size.width*.27f) m.move(distance>0)
                }) { _,delta -> distance+=delta }
            },contentAlignment=Alignment.TopCenter) {
                Scene(look,dark,m.wallpaper)
                key(m.tab,m.page,m.profile,m.active) {
                    when (m.tab) {
                        "tasks","bots" -> Library(m)
                        "sync" -> SyncPanel(m)
                        else -> Tools(m)
                    }
                }
            }
        }
        if(m.sidebar) Sidebar(m)
        m.form?.let { if(it.text("kind")=="settings") Settings(m,it) else Editor(m,it) }
        if(m.error.isNotEmpty()) AlertDialog(onDismissRequest={m.error=""},title={Text("確認してください")},
            text={Text(m.error)},confirmButton={TextButton(onClick={m.error=""}) {Text("閉じる")}})
    }
    }
}

@Composable
fun Choice(label:String, value:String, items:Map<String,String>, change:(String)->Unit) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick={expanded=true},modifier=Modifier.fillMaxWidth()) {
            Text(label,modifier=Modifier.padding(end=10.dp))
            Text(items[value] ?: value,Modifier.weight(1f),maxLines=2,overflow=TextOverflow.Ellipsis)
            Icon(Icons.Default.KeyboardArrowDown,null)
        }
        DropdownMenu(expanded=expanded,onDismissRequest={expanded=false}) {
            items.forEach { (id,name) ->
                DropdownMenuItem(text={Text(name)},onClick={expanded=false;change(id)})
            }
        }
    }
}

private val content = Modifier.widthIn(max=700.dp).fillMaxWidth()
private val spaced = Arrangement.spacedBy(12.dp)
fun Mobile.rowGap(normal:Int)=when(home.text("density")){"compact"->4.dp;"roomy"->18.dp;else->normal.dp}
fun Mobile.monoFont():FontFamily {
    val name=home.optJSONObject("appearance")?.text("font.mono").orEmpty()
    return if(name.isEmpty())FontFamily.Monospace else FontFamily(android.graphics.Typeface.create(name,0))
}

@Composable
private fun Library(m:Mobile) {
    val look=m.home.optJSONObject("appearance") ?: JSONObject()
    val rows=m.home.rows("tasks")
    val split=m.tab=="tasks" && look.text("panel.overlay")=="0"
    var selected by remember(m.active,m.profile) {mutableStateOf("")}
    val current=rows.find {it.text("id")==selected} ?: rows.firstOrNull()
    if(!split || current==null) LibraryList(m,""){m.edit(if(m.tab=="tasks")"task" else "bot",it)}
    else BoxWithConstraints(Modifier.fillMaxSize()) {
        if(maxWidth>=680.dp) {
            val three=look.text("mobile.columns")=="3" && maxWidth>=900.dp
            Row(Modifier.fillMaxSize()) {
                if(three) LazyColumn(Modifier.width(195.dp).padding(8.dp)) {
                    item {Text("ワークスペース",style=MaterialTheme.typography.titleMedium)}
                    item {TextButton(onClick={m.workspace="";m.refresh()}){Text("すべて")}}
                    item {TextButton(onClick={m.workspace="unfiled";m.refresh()}){Text("未分類")}}
                    items(m.home.rows("workspaces")){row->
                        TextButton(onClick={m.workspace=row.text("id");m.refresh()}){Text(row.text("badge")+row.text("name"))}
                    }
                    item {TextButton(onClick={m.edit("workspace")}){Text("追加")}}
                }
                Box(Modifier.weight(1.35f)){LibraryList(m,current.text("id")){selected=it}}
                InlineTask(m,current,Modifier.weight(1f).fillMaxHeight())
            }
        }else Column(Modifier.fillMaxSize()){
            Box(Modifier.weight(1.6f)){LibraryList(m,current.text("id")){selected=it}}
            InlineTask(m,current,Modifier.weight(1f).fillMaxWidth())
        }
    }
}

@Composable
private fun InlineTask(m:Mobile,task:JSONObject,modifier:Modifier) {
    Surface(modifier.padding(8.dp),shape=RoundedCornerShape(22.dp),tonalElevation=4.dp) {
        Column(Modifier.padding(14.dp)) {
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
                Text(task.text("title"),style=MaterialTheme.typography.titleLarge)
                Text(listOf(status[task.text("status")].orEmpty(),task.text("deadline"),task.text("percent")+"%").filter {it.isNotEmpty()}.joinToString("  ·  "))
                SelectionContainer {Text(task.text("description"))}
                Text(task.strings("labels").joinToString("  ·  "))
            }
            Row {
                OutlinedButton(onClick={m.toggle(task)}){Text(if(task.text("status")=="completed")"再開" else "完了")}
                Spacer(Modifier.weight(1f))
                Button(onClick={m.edit("task",task.text("id"))}) { Text("詳細を編集") }
            }
        }
    }
}

@Composable
private fun LibraryList(m: Mobile,selected:String,open:(String)->Unit) {
    val tasks = m.tab=="tasks"
    val rows = m.home.rows(m.tab)
    val spaces = m.home.rows("workspaces").associate { it.text("id") to it.text("badge")+it.text("name") }
    val gap=m.rowGap(10)
    val list=rememberLazyListState()
    LaunchedEffect(m.workspace,m.query,m.order,m.filter) { list.scrollToItem(0) }
    LazyColumn(modifier=content,state=list,contentPadding=PaddingValues(16.dp,16.dp,16.dp,96.dp),
        verticalArrangement=Arrangement.spacedBy(gap)) {
        if (tasks) {
            item {
                val done=m.home.optInt("completed")
                val total=m.home.optInt("total")
                Card(colors=CardDefaults.cardColors(containerColor=MaterialTheme.colorScheme.surface)) {
                    Column(Modifier.fillMaxWidth().padding(20.dp),verticalArrangement=spaced) {
                        Text("$done / $total 件完了",fontWeight=FontWeight.Bold,style=MaterialTheme.typography.titleLarge)
                        LinearProgressIndicator(progress={done.toFloat()/total.coerceAtLeast(1)},modifier=Modifier.fillMaxWidth(),
                            color=Color(0xff309775))
                    }
                }
            }
            item {
                var query by rememberSaveable { mutableStateOf(m.query) }
                OutlinedTextField(query,{query=it},modifier=Modifier.fillMaxWidth(),singleLine=true,
                    label={Text("タスク・コメントを検索")},shape=RoundedCornerShape(18.dp),
                    keyboardOptions=KeyboardOptions(imeAction=ImeAction.Search),
                    keyboardActions=KeyboardActions(onSearch={m.query=query;m.refresh()}),
                    trailingIcon={IconButton(onClick={m.query=query;m.refresh()}) {Icon(Icons.Default.Search,"検索")}})
            }
            item {
                LazyRow(horizontalArrangement=Arrangement.spacedBy(8.dp)) {
                    (mapOf("" to "すべて","unfiled" to "未分類")+spaces).forEach { (id,name) ->
                        item { FilterChip(selected=m.workspace==id,onClick={m.workspace=id;m.refresh()},label={Text(name)}) }
                    }
                    item { AssistChip(onClick={m.edit("workspace")},label={Text("＋ ワークスペース")}) }
                }
                Row(horizontalArrangement=Arrangement.spacedBy(6.dp)) {
                    Box(Modifier.weight(1f)) {
                        Choice("",m.filter,mapOf("" to "全状態","home" to "期限 30 日以内","open" to "未完了","finished" to "完了・中止")) {m.filter=it;m.refresh()}
                    }
                    Box(Modifier.weight(1f)) {
                        Choice("",m.order,mapOf("" to "標準順","due" to "期限順","priority" to "優先度順","new" to "更新順")) {m.order=it;m.refresh()}
                    }
                }
            }
        } else item { Text("「bot のみ」は名前と指示を同期します。「bot・記憶・会話の装飾」を選んだ場合は、記憶と使用画像も共有します。",style=MaterialTheme.typography.bodyMedium) }
        if (rows.isEmpty()) item { Text("該当する項目がありません",Modifier.padding(24.dp)) }
        items(rows,key={it.text("id")}) { row ->
            val done=row.text("status")=="completed"
            val look=m.home.optJSONObject("appearance")
            val cards=look?.text("list.cards")=="1"
            val fill=if(selected==row.text("id"))MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface.copy(alpha=if(look?.text("panels.float")=="1")0.78f else 1f)
            val hover=remember {MutableInteractionSource()}
            val over by hover.collectIsHoveredAsState()
            val feel=look?.text("feel").orEmpty()
            Card(onClick={open(row.text("id"))},interactionSource=hover,
                border=if(over)BorderStroke(if(feel=="crisp")2.dp else 1.dp,if(feel=="glass")Color.White.copy(alpha=0.65f) else MaterialTheme.colorScheme.primary)else null,
                shape=RoundedCornerShape(if(cards)18.dp else 6.dp),
                elevation=CardDefaults.cardElevation(defaultElevation=if(cards)4.dp else 0.dp),
                colors=CardDefaults.cardColors(containerColor=if(over && feel=="tint") MaterialTheme.colorScheme.primaryContainer else fill)) {
                Row(Modifier.fillMaxWidth().padding(8.dp,gap),verticalAlignment=Alignment.CenterVertically) {
                    if(tasks) Checkbox(done,{m.toggle(row)},Modifier.testTag("complete"))
                    else BotBadge(row,botColors[row.text("color")] ?: accent)
                    Column(Modifier.weight(1f),verticalArrangement=Arrangement.spacedBy(4.dp)) {
                        Text(row.text(if(tasks)"title" else "name"),fontWeight=FontWeight.SemiBold)
                        val meta=if(tasks) listOfNotNull(status[row.text("status")],spaces[row.text("workspace")]?:"未分類",
                            row.text("deadline").ifEmpty{null},row.optInt("percent").takeIf{it>0}?.let{"$it%"}).joinToString("  ·  ")
                        else row.text("instructions").ifEmpty{"指示なし"}
                        Text(meta,style=MaterialTheme.typography.bodySmall,maxLines=2,overflow=TextOverflow.Ellipsis,
                            color=if(row.optBoolean("overdue"))MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant)
                        if(row.strings("columns").isNotEmpty())Text(row.strings("columns").joinToString(" · "),style=MaterialTheme.typography.labelMedium)
                        if(row.strings("labels").isNotEmpty()) Text(row.strings("labels").joinToString(" · "),style=MaterialTheme.typography.labelMedium)
                    }
                }
                if (!tasks) {
                    val id=row.text("id")
                    TextButton(onClick={m.conversation(id)},modifier=Modifier.padding(horizontal=12.dp)) { Text("新しい会話") }
                    m.home.rows("chats").filter { it.text("bot")==id }.forEach { chat ->
                        TextButton(onClick={m.conversation(id,chat.text("id"))},modifier=Modifier.padding(horizontal=12.dp)) {
                            Text(chat.text("title"),maxLines=1,overflow=TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Editor(m: Mobile, form: JSONObject) {
    val chat=form.text("kind")=="chat"
    val original=form.getJSONObject("values")
    val artifact=form.text("kind")=="artifact"
    val primary=when(form.text("kind")) {
        "task","artifact" -> "title"
        "bot","workspace","person" -> "name"
        else -> ""
    }
    val values=m.editorValues
    var browsing by remember {mutableStateOf(false)}
    if(browsing) androidx.compose.ui.window.Dialog(onDismissRequest={browsing=false},properties=androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth=false)) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.imePadding()){
                TextButton(onClick={browsing=false}) {Text("ブラウザを閉じる")}
                BrowserPane(m,values["message"].orEmpty()){quote->
                    values["message"]=values["message"].orEmpty()+"\n\n"+quote
                    browsing=false
                }
            }
        }
    }
    val list=rememberLazyListState()
    LaunchedEffect(form.strings("notes").size) {
        if(chat) list.scrollToItem(0)
    }
    val schedule=form.text("kind")=="schedule"
    val picker=rememberLauncherForActivityResult(OpenDocument()) { uri ->
        if(uri!=null) m.importFile(uri,form.text("id"),if(artifact)form else null,schedule)
    }
    var attachment by rememberSaveable { mutableStateOf("") }
    val writer=rememberLauncherForActivityResult(CreateDocument("application/octet-stream")) { uri ->
        if(uri!=null && attachment.isNotEmpty()) m.exportFile(uri,attachment,schedule=schedule)
    }
    val bundle=rememberLauncherForActivityResult(CreateDocument("application/zip")) { uri ->
        if(uri!=null) m.exportFile(uri,null,form)
    }
    val saved=values.all { (k,v) -> k=="version" || original.text(k)==v }
    val version=values["version"].orEmpty()
    var confirm by remember { mutableStateOf(false) }
    if(confirm) AlertDialog(onDismissRequest={confirm=false},title={Text("第 $version 版を復元しますか？")},
        text={Text("本文とファイルを新しい版として保存します。現在の版も履歴に残ります。")},
        confirmButton={Button(onClick={confirm=false;m.restore(form,version)}) {Text("復元")}},
        dismissButton={TextButton(onClick={confirm=false}) {Text("キャンセル")}})
    var removingFile by remember(form){mutableStateOf<JSONObject?>(null)}
    removingFile?.let { file ->
        AlertDialog(onDismissRequest={removingFile=null},title={Text("添付を削除しますか？")},text={Text(file.text("name"))},
            confirmButton={TextButton(onClick={removingFile=null;m.detach(form,file)},enabled=!m.busy){Text("削除")}},
            dismissButton={TextButton(onClick={removingFile=null}){Text("キャンセル")}})
    }
    var deleting by remember {mutableStateOf(false)}
    if(deleting) AlertDialog(onDismissRequest={deleting=false},title={Text("この項目を削除しますか？")},
        text={Text(if(form.text("kind")=="workspace")"子ワークスペースやここだけに所属するタスク、担当者も削除されます。" else "関連するデータと未保存の編集も失われる場合があります。")},
        confirmButton={Button(onClick={deleting=false;m.deleteItem(form)}){Text("削除")}},
        dismissButton={TextButton(onClick={deleting=false}){Text("キャンセル")}})
    var discard by remember { mutableStateOf(false) }
    if(discard) AlertDialog(onDismissRequest={discard=false},title={Text("下書きを破棄しますか？")},
        confirmButton={TextButton(onClick={discard=false;m.removeDraft(form)}) {Text("破棄する")}},
        dismissButton={TextButton(onClick={discard=false}) {Text("キャンセル")}})
    m.preview?.let { DocumentPreview(it) {m.closePreview()} }
    var fullEditor by remember(form,m.lowerEditor){mutableStateOf(!m.lowerEditor)}
    val keyboardOpen=WindowInsets.ime.getBottom(androidx.compose.ui.platform.LocalDensity.current)>0
    ModalBottomSheet(onDismissRequest={if(!m.busy)m.closeEditor()},sheetState=rememberModalBottomSheetState(skipPartiallyExpanded=true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal=20.dp),verticalAlignment=Alignment.CenterVertically) {
            Text(form.text("title"),Modifier.weight(1f),style=MaterialTheme.typography.titleLarge,fontWeight=FontWeight.Bold)
            if(m.lowerEditor)TextButton(onClick={fullEditor=!fullEditor}){Text(if(fullEditor)"下半分" else "全体")}
            TextButton(onClick={m.closeEditor()},enabled=!m.busy){Text("閉じる")}
        }
        if(chat && m.busy) LinearProgressIndicator(modifier=Modifier.fillMaxWidth())
        Column(Modifier.imePadding().fillMaxWidth().then(if(!fullEditor && !keyboardOpen)Modifier.fillMaxHeight(.45f) else Modifier)) {
        LazyColumn(state=list,contentPadding=PaddingValues(20.dp),verticalArrangement=Arrangement.spacedBy(m.rowGap(12)),modifier=Modifier.weight(1f,fill=false)) {
            if(m.drafts.any { it.source===form }) item {
                TextButton(onClick={discard=true},enabled=!m.busy) {Text("この下書きを破棄",color=MaterialTheme.colorScheme.error)}
            }
            if(chat) {
                item { Text("指定した接続先に入力とこの会話の全文を送ります。bot の記憶は送りません。") }
                form.rows("history").lastOrNull {it.text("k")=="assistant"}?.let { reply ->
                    item { OutlinedButton(onClick={m.edit("artifact",draft=reply.text("t"))}) { Text("回答からアーティファクトを作る") } }
                }
                item { Transcript(form) }
                if(form.text("result").isNotEmpty())item {
                    var expanded by remember(form){mutableStateOf(false)}
                    TextButton(onClick={expanded=!expanded}) { Text("端末での実行結果") }
                    if(expanded)SelectionContainer { Text(form.text("result"),fontFamily=m.monoFont()) }
                }
                item { ChatCommands(m) }
                val jobs=m.home.optJSONObject("jobs")
                if(jobs?.optBoolean("links")==true || jobs?.optBoolean("slack")==true) item {
                    OutlinedButton(onClick={browsing=true}) { Text("ブラウザで開いてメッセージに引用") }
                }
            }
            if(artifact) {
                item {
                    val body=form.rows("fields").first {it.text("id")=="body"}
                    Field(m,form,body)
                }
            }
            items(form.rows("fields").filter { field ->
                when (field.text("id")) {
                    primary -> false
                    "body" -> !artifact
                    "message" -> !chat
                    "token" -> !chat || values["endpoint"]?.startsWith(localAgent)!=true
                    "acpAgent" -> !chat || values["endpoint"]?.startsWith(localAgent)==true
                    "parts" -> values["format"]=="composed"
                    "weekdays" -> values["repeat"]=="week"
                    "every","from","at" -> !values["repeat"].isNullOrEmpty()
                    else -> true
                }
            },key={it.text("id")}) { field ->
                if(form.text("kind")=="bot" && field.text("id")=="icon"){
                    val icon=values["icon"].orEmpty()
                    if(!customBotIcon(icon))Field(m,form,field)
                    BotImagePicker(m,form.text("id"),icon){values["icon"]=it}
                }else Field(m,form,field)
                if(field.text("id") in setOf("background","bubbles")) ChatStyleOptions(values,field.text("id"))
            }
            if(artifact) {
                item {
                    if(form.text("id").isNotEmpty()) {
                        if(!saved) Text("ファイルの追加・書き出し・復元の前に編集を保存してください。")
                        if(version.isNotEmpty()) OutlinedButton(onClick={confirm=true},enabled=saved && !m.busy) {Text("この版を復元")}
                        OutlinedButton(onClick={bundle.launch("Artifact.zip")},enabled=saved && !m.busy) {Text("保存済みの最新版を ZIP で書き出す")}
                        OutlinedButton(onClick={picker.launch(arrayOf("*/*"))},enabled=saved && !m.busy) {Text("素材ファイルを追加（すぐに保存）")}
                        form.rows("files").forEach { file -> SelectionContainer { Text(file.text("name")) } }
                    }
                }
            }
            if(form.text("pluginError").isNotEmpty())item {Text(form.text("pluginError"))}
            items(form.rows("plugins")){pkg->PluginDetails(m,form,pkg)}
            if((form.text("kind")=="task" || schedule) && form.text("id").isNotEmpty()) {
                item { OutlinedButton(onClick={picker.launch(arrayOf("*/*"))}) {Text("ファイルを添付（すぐに保存）")} }
                items(form.rows("files")) { file ->
                    Row(verticalAlignment=Alignment.CenterVertically){
                        TextButton(onClick={attachment=file.text("id");writer.launch(file.text("name").substringAfterLast('/'))},modifier=Modifier.weight(1f)){Text(file.text("name"))}
                        TextButton(onClick={removingFile=file},enabled=!m.busy){Text("添付を削除",color=MaterialTheme.colorScheme.error)}
                    }
                }
            }
            if(form.text("id").isNotEmpty() && form.text("kind") in setOf("task","workspace","person","artifact","bot","schedule","rule","routine","catch"))item{
                TextButton(onClick={deleting=true}){Text("この項目を削除",color=MaterialTheme.colorScheme.error)}
            }
            if(form.text("kind")=="task" && form.optJSONArray("notes")?.length()!=0) item { Text("コメントと履歴",fontWeight=FontWeight.SemiBold) }
            if(!chat) items(form.strings("notes")) { SelectionContainer { Text(it,style=MaterialTheme.typography.bodyMedium) } }
        }
        form.rows("fields").firstOrNull {it.text("id")==primary}?.let {field ->
            Box(Modifier.fillMaxWidth().padding(horizontal=16.dp)) {Field(m,form,field)}
        }
        if(chat && form.text("acpUsage").isNotEmpty()) {
            val usage=form.text("acpUsage")
            var open by remember(usage){mutableStateOf(false)}
            TextButton(onClick={open=true}){Text("ACP 使用状況　"+usage.lineSequence().first(),maxLines=1,overflow=TextOverflow.Ellipsis)}
            if(open) AlertDialog(onDismissRequest={open=false},title={Text("ACP 使用状況")},
                text={LazyColumn { item { Text(usage) } }},confirmButton={TextButton(onClick={open=false}){Text("閉じる")}})
        }
        if(form.text("kind")!="stats") Row(Modifier.fillMaxWidth().padding(12.dp),verticalAlignment=Alignment.CenterVertically) {
            if(chat) OutlinedTextField(values["message"].orEmpty(),{values["message"]=it},label={Text("メッセージ")},maxLines=4,modifier=Modifier.weight(1f))
            else {
                if(artifact) TextButton(onClick={m.showPreview(form,values.toMap())},enabled=!m.busy,modifier=Modifier.testTag("preview")) {Text("プレビュー")}
                if(!saved) TextButton(onClick={m.keepDraft()},enabled=!m.busy) {Text("後で続ける")}
                Spacer(Modifier.weight(1f))
            }
            if(chat && form.text("routine").isEmpty() && !values["message"].isNullOrEmpty())TextButton(onClick={m.keepDraft()},enabled=!m.busy){Text("後で続ける")}
            val request=form.optJSONObject("pending")
            if(chat && request!=null)ProposalReview(m,form,request)
            else Button(onClick={m.save(form,values.toMap())},enabled=!m.busy) {Text(if(chat)"送信" else "保存")}
        }
        }
    }
}

@Composable
private fun Tools(m: Mobile) {
    if(m.page=="ブラウザ"){BrowserPane(m);return}
    if(m.page=="ターミナル"){ ConsoleScreen(m);return }
    val reader=rememberLauncherForActivityResult(OpenDocument()) { it?.let { m.importFile(it,null) } }
    val writer=rememberLauncherForActivityResult(CreateDocument("application/zip")) { it?.let { m.exportFile(it,null) } }
    LazyColumn(modifier=content,verticalArrangement=Arrangement.spacedBy(m.rowGap(12)),contentPadding=PaddingValues(16.dp)) {
        when(m.page) {
            "" -> {
                item { Button(onClick={m.edit("settings")},modifier=Modifier.fillMaxWidth().testTag("settings")) { Text("設定") } }
                item { OutlinedButton(onClick={m.edit("stats")},modifier=Modifier.fillMaxWidth()) {Text("統計")} }
                items(listOf("プロファイル","ワークスペース","担当者","アーティファクト","タイマー","通知","定時タスク","bot ルーティン","AI ルール","ブラウザ","ターミナル","インポートとエクスポート")) { name ->
                    Card(onClick={m.navigate("more",name)},colors=CardDefaults.cardColors(containerColor=MaterialTheme.colorScheme.surface)) {
                        ListItem(headlineContent={Text(name)},trailingContent={Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight,null)})
                    }
                }
            }
            "プロファイル" -> {
                items(m.profiles.keys().asSequence().toList()) { key ->
                    OutlinedButton(onClick={m.chooseProfile(key,m.profiles.text(key))},modifier=Modifier.fillMaxWidth()) {
                        if(key==m.profile) Icon(Icons.Default.Check,null)
                        Text(m.profiles.text(key))
                    }
                }
                item {
                    var name by rememberSaveable { mutableStateOf("") }
                    OutlinedTextField(name,{name=it},label={Text("新しいプロファイル名")},singleLine=true,modifier=Modifier.fillMaxWidth())
                    Button(onClick={m.chooseProfile(null,name)},enabled=!m.busy && name.isNotBlank()) {Text("作成して切り替え")}
                }
            }
            "ワークスペース","担当者" -> {
                val kind=if(m.page=="担当者")"person" else "workspace"
                item { Button(onClick={m.edit(kind)}) { Text(m.page+"を追加") } }
                items(m.home.rows(if(kind=="person")"people" else "workspaces")) { row ->
                    OutlinedButton(onClick={m.edit(kind,row.text("id"))},modifier=Modifier.fillMaxWidth()) {Text(row.text("badge")+row.text("name"))}
                }
            }
            "最近の外部通知" -> item { IncomingList(m) }
            "アーティファクト","定時タスク","bot ルーティン","AI ルール","外部通知のルール" -> {
                val kind=when(m.page) {
                    "アーティファクト" -> "artifact"
                    "定時タスク" -> "schedule"
                    "bot ルーティン" -> "routine"
                    "外部通知のルール" -> "catch"
                    else -> "rule"
                }
                item {
                    if(kind=="routine") Text(if(m.home.optJSONObject("jobs")?.optBoolean("auto")==true) "アプリの使用中に実行します。結果は bot の会話から確認できます。" else "予定を確認して会話で実行します。自動送信はしません。")
                    if(kind=="rule") Text("送信するルールを会話で確認できます。")
                    Button(onClick={m.edit(kind)}) {Text(m.page+"を追加")}
                }
                items(m.home.rows(kind),key={it.text("id")}) { row ->
                    Card(onClick={m.edit(kind,row.text("id"))}) {
                        ListItem(headlineContent={Text(row.text("name"))},supportingContent={Text(row.text("detail"))})
                        if(kind=="catch") RemoveFilter(m,row.text("id"))
                        if(kind=="routine") TextButton(onClick={m.conversation(row.text("bot"),routine=row.text("id"))}) {Text("会話で実行")}
                    }
                }
            }
            "通知" -> {
                item {
                    if(m.home.rows("notices").isEmpty()) Text("通知はありません")
                    else Button(onClick=m::markRead) {Text("すべて既読にする")}
                }
                items(m.home.rows("notices")) {
                    Text(it.text("text"),fontWeight=if(it.optBoolean("unread")) FontWeight.Bold else FontWeight.Normal)
                }
            }
            "タイマー" -> item { Clocks(m) }
            "インポートとエクスポート" -> item {
                Text("プロファイルの ZIP を新しいプロファイルで開きます。元のプロファイルはそのまま残ります。")
                Button(onClick={reader.launch(arrayOf("application/zip","application/x-zip-compressed"))}) {Text("ZIP から読み込む")}
                Spacer(Modifier.height(24.dp))
                Text("書き出す ZIP は暗号化されません。添付や bot の記憶など機密情報を含む場合があります。安全な場所に保管してください。")
                OutlinedButton(onClick={writer.launch("Malakt.zip")}) {Text("このプロファイルを書き出す")}
            }
        }
    }
}

@Composable
private fun Clocks(m: Mobile) {
    val state=m.clock
    LaunchedEffect(Unit) {
        while(true) {
            if(m.form==null && m.error.isEmpty() && !m.busy) m.tick()
            delay(1000)
        }
    }
    Column(verticalArrangement=spaced) {
        Text("ポモドーロ  "+state.text("phase"),style=MaterialTheme.typography.titleLarge)
        Text(state.text("focus"),style=MaterialTheme.typography.displayMedium,fontFamily=FontFamily.Monospace)
        Choice("作業",state.text("task"),mapOf("" to "指定なし")+m.home.rows("tasks").associate {it.text("id") to it.text("title")}) {m.tick("select",it)}
        Row {
            if(state.optBoolean("active")) Button(onClick={m.tick("pause")}) {Text("一時停止")}
            else Button(onClick={m.tick("work")}) {Text("開始")}
            TextButton(onClick={m.tick("skip")}) {Text("スキップ")}
            TextButton(onClick={m.tick("stop")}) {Text("終了")}
        }
        TextButton(onClick={m.edit("focus")}) {Text("作業と休憩の設定")}
        HorizontalDivider()
        Choice("モード",state.text("mode"),mapOf("countdown" to "カウントダウン","stopwatch" to "ストップウォッチ")) {m.tick(it)}
        Text(state.text("timer"),style=MaterialTheme.typography.displayMedium,fontFamily=FontFamily.Monospace)
        if(state.text("mode")=="countdown") {
            var minutes by rememberSaveable { mutableStateOf("") }
            Row(verticalAlignment=Alignment.CenterVertically) {
                OutlinedTextField(minutes,{minutes=it},singleLine=true,label={Text("分")},modifier=Modifier.weight(1f),
                    keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Number))
                TextButton(enabled=minutes.toIntOrNull() in 1..1440,onClick={m.tick("length",length=minutes.toInt()*60)}) {Text("時間を設定")}
            }
        }
        Row {
            if(state.optBoolean("running")) Button(onClick={m.tick("hold")}) {Text("一時停止")}
            else Button(onClick={m.tick("start")}) {Text("開始")}
            TextButton(onClick={m.tick("reset")}) {Text("リセット")}
        }
    }
}

@Composable
private fun SyncPanel(m: Mobile) {
    LazyColumn(modifier=content,verticalArrangement=Arrangement.spacedBy(m.rowGap(12)),contentPadding=PaddingValues(16.dp)) {
        if(m.phase.isEmpty() && m.addresses.isEmpty()) {
            item {
                Text("同じネットワークで両端末の同期範囲をそろえ、片方で接続を待ちます。")
                Choice("同期範囲",m.scope,scopes) {m.scope=it}
                Text(if(m.scope=="bot_details") "全 bot の名前・指示に加え、記憶、アイコン、吹き出し、背景と使用画像を送ります。記憶に秘密情報がないか確認してください。会話履歴・自動実行・キーは含みません。" else if(m.scope=="work") "「仕事一式」はワークスペース、タスクの詳細と親子・副所属、繰り返し条件、コメント、添付、アーティファクトと素材を送ります。ファイルの内容も共有されます。bot・キー・削除は対象外です。" else "タスクはタイトル・説明・状態・期限・主所属を共有します。bot は名前と指示だけが対象です。指示に秘密情報がないか確認してください。")
            }
            item { Button(onClick=m::listen,enabled=!m.busy,modifier=Modifier.fillMaxWidth()) {Text("接続を待つ")} }
            item { HorizontalDivider() }
            item {
                OutlinedTextField(m.endpoint,{m.endpoint=it},label={Text("相手の IP アドレスとポート")},singleLine=true,modifier=Modifier.fillMaxWidth())
                OutlinedButton(onClick={m.start(m.endpoint.trim(),false)},enabled=m.endpoint.isNotBlank() && !m.busy,
                    modifier=Modifier.fillMaxWidth()) {Text("接続する")}
            }
        } else {
            item {
                Text(scopes.getValue(m.scope),fontWeight=FontWeight.Bold)
                Text(m.phase.ifEmpty {"待ち受けるアドレスを選択"},style=MaterialTheme.typography.titleLarge)
                if(m.address.isNotEmpty()) SelectionContainer {Text(m.address)}
                TextButton(onClick=m::cancel) {Text("中止")}
            }
            items(m.addresses) { host -> OutlinedButton(onClick={m.start("$host:0",true)}) { Text(host) } }
            if(m.phase=="照合コードの確認") item {
                Text(m.code,fontFamily=FontFamily.Monospace,style=MaterialTheme.typography.headlineMedium)
                Text("相手の画面と同期範囲、コードの全桁を照合してください。一つでも違えば中止してください。")
                Button(onClick=m::approve,enabled=!m.busy) {Text("一致したので承認")}
            }
            if(m.phase=="受信内容の確認") {
                itemsIndexed(m.changes) { i, change ->
                    val key=change.text("field")
                    fun value(k:String):String {
                        val v=change.text(k)
                        return (if(key=="status") status[v]?:v else v).ifEmpty{"（なし）"}
                    }
                    Card {
                        Column(Modifier.fillMaxWidth().padding(16.dp),verticalArrangement=spaced) {
                            Text(change.text("name")+" · "+(fields[key]?:key),fontWeight=FontWeight.SemiBold)
                            Text("手元　"+value("before"))
                            Text("相手　"+value("after"))
                            if(change.optBoolean("conflict")) {
                                Choice("競合",m.choices[i]?.toString()?:"選んでください",mapOf("false" to "手元を残す","true" to "相手を採用")) {m.choices[i]=it.toBoolean()}
                            }
                        }
                    }
                }
                item {
                    if(m.changes.isEmpty()) Text("受信した変更はありません")
                    Button(onClick=m::applyChanges,enabled=!m.busy && m.changes.indices.all { !m.changes[it].optBoolean("conflict") || it in m.choices }) {Text("この端末に反映")}
                }
            }
        }
    }
}

@Composable
fun Field(m:Mobile,form:JSONObject,field:JSONObject) {
    val values=m.editorValues
    val chat=form.text("kind")=="chat"
    val id=field.text("id")
                val value=values[id].orEmpty()
                val label=field.text("name")
                val options=field.rows("choices").associate { it.text("id") to it.text("name") }
                when (val input=field.text("input")) {
                    "preset" -> Column {
                        ThemeStrip(values,field.rows("choices"))
                        OutlinedTextField(values["presetName"].orEmpty(),{values["presetName"]=it},label={Text("今のテーマを保存（名前）")},singleLine=true,modifier=Modifier.fillMaxWidth())
                    }
                    "range" -> Column {
                        Text("$label　$value")
                        Slider(value.toFloatOrNull() ?: 0f,{values[id]=it.toInt().toString()},valueRange=0f..field.rows("choices").first().getInt("max").toFloat())
                    }
                    "choice" -> Choice(label,value,options) {values[id]=it}
                    "toggle" -> Column {
                        Row(verticalAlignment=Alignment.CenterVertically) {
                            Text(label,Modifier.weight(1f))
                            Switch(value=="true",{values[id]=it.toString()})
                        }
                        if(chat && value=="true") Text(if(id=="expanded_read") "予定、作業記録、通知、アーティファクト、bot・ルール・ワークスペースの設定などの読み取り結果が接続先に送られます。最大で追加3回の API 利用料がかかります。" else if(id=="expanded_write") "一括変更は最大12件。削除は単独で確認します。自動処理の設定を有効にすると通信や利用料が発生する場合があります。" else if(id=="propose") "タスクなどの変更や有効なプラグインの操作を提案します。操作の定義だけを送り、確認するまで実行しません。" else if(id=="tools") "タスク、担当者、ワークスペース、読み取り専用プラグインの結果を接続先に送信します。最大で追加3回の API 利用料がかかります。" else if(id=="style") "返信時に会話の背景色・動きと吹き出しの色を更新します。" else form.text(if(id=="include")"instructions" else "rules"))
                    }
                    "secret" -> OutlinedTextField(value,{values[id]=it},label={Text(label)},singleLine=true,
                        modifier=Modifier.fillMaxWidth(),visualTransformation=PasswordVisualTransformation(),
                        keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Password))
                    "multi" -> Column {
                        Text(label)
                        val selected=value.split(',').filter(String::isNotEmpty)
                        options.forEach { (key,name) ->
                            Row(verticalAlignment=Alignment.CenterVertically) {
                                Checkbox(key in selected,{values[id]=(if(it)selected+key else selected-key).joinToString(",")})
                                Text(name)
                            }
                        }
                    }
                    else -> OutlinedTextField(value,{values[id]=it},enabled=!m.busy,label={Text(label)},modifier=Modifier.fillMaxWidth().testTag("input-$id"),
                        minLines=if(input=="area")3 else 1,singleLine=input!="area",
                        placeholder=if(input=="date")({Text("明日、または YYYY-MM-DD HH:mm")}) else null,
                        keyboardOptions=KeyboardOptions(keyboardType=if(input=="number")KeyboardType.Number else KeyboardType.Text))
                }
 }

@Composable
private fun ProposalReview(m:Mobile,form:JSONObject,request:JSONObject) {
    var open by remember(form){mutableStateOf(false)}
    var confirmedRemoval by remember(request){mutableStateOf(false)}
    Button(onClick={confirmedRemoval=false;open=true},enabled=!m.busy){ Text("変更案を確認") }
    if(open && !m.locked)AlertDialog(onDismissRequest={open=false},title={Text("変更案の確認")},text={
        Column(Modifier.verticalScroll(rememberScrollState()),verticalArrangement=Arrangement.spacedBy(12.dp)) {
            Text(request.text("label"),fontWeight=FontWeight.Bold)
            if(request.text("target").isNotEmpty())Text(request.text("target"))
            Text(request.text("name"),fontFamily=FontFamily.Monospace)
            SelectionContainer { Text(request.text("args"),fontFamily=FontFamily.Monospace) }
            Text("このプロファイルに反映します。実行結果は自動で送信しません。")
            if(request.optBoolean("destructive"))Row(verticalAlignment=Alignment.CenterVertically){
                Checkbox(confirmedRemoval,{confirmedRemoval=it})
                Text("削除・取り消しの対象と影響を確認しました")
            }
        }
    },confirmButton={Button(onClick={open=false;m.review(form,true)},enabled=!m.busy && (!request.optBoolean("destructive") || confirmedRemoval)){Text("今回だけ実行")}},
        dismissButton={TextButton(onClick={open=false;m.review(form,false)},enabled=!m.busy){Text("変更案を取り消す")}})
}
