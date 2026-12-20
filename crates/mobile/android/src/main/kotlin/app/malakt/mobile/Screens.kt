@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
package app.malakt.mobile

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.*
import androidx.compose.foundation.*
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

private val titles = mapOf("tasks" to "タスク","bots" to "bot","sync" to "端末間同期","more" to "その他")
private val icons = listOf(Icons.AutoMirrored.Filled.List,Icons.Default.AccountBox,Icons.Default.Refresh,Icons.Default.MoreVert)
private val status = mapOf("needs_action" to "未着手","in_process" to "進行中","completed" to "完了","cancelled" to "中止")
private val scopes = mapOf("tasks" to "ワークスペースとタスク","bots" to "bot のみ","profile" to "両方（このプロファイル）")
private val fields = mapOf("name" to "名前","instructions" to "指示","title" to "タイトル","status" to "状態","description" to "説明","due" to "期限","workspace" to "ワークスペース","parent" to "親")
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
    MaterialTheme(colorScheme=colors) {
        BackHandler(m.form==null && (m.tab!="tasks" || m.page!="")) {
            when {
                m.phase.isNotEmpty() -> m.cancel()
                m.page.isNotEmpty() -> m.back()
                else -> m.navigate("tasks")
            }
        }
        Scaffold(
            topBar = {
                TopAppBar(
                    title={ Text(m.page.ifEmpty { titles.getValue(m.tab) },fontWeight=FontWeight.Bold) },
                    navigationIcon={ if (m.page!="") IconButton(onClick=m::back) { Icon(Icons.AutoMirrored.Filled.ArrowBack,"戻る") } },
                    actions={ Text(m.profiles.text(m.profile),Modifier.widthIn(max=160.dp).padding(end=18.dp),
                        maxLines=1,overflow=TextOverflow.Ellipsis,style=MaterialTheme.typography.labelLarge) },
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
                NavigationBar {
                    titles.keys.forEachIndexed { i, id ->
                        NavigationBarItem(selected=m.tab==id,onClick={m.navigate(id)},
                            icon={ Icon(icons[i],null) },label={Text(titles.getValue(id))},modifier=Modifier.testTag(id))
                    }
                }
            }
        ) { insets ->
            Box(Modifier.fillMaxSize().padding(insets).imePadding(),contentAlignment=Alignment.TopCenter) {
                key(m.tab,m.page,m.profile) {
                    when (m.tab) {
                        "tasks","bots" -> Library(m)
                        "sync" -> SyncPanel(m)
                        else -> Tools(m)
                    }
                }
            }
        }
        m.form?.let { Editor(m,it) }
        if(m.error.isNotEmpty()) AlertDialog(onDismissRequest={m.error=""},title={Text("確認してください")},
            text={Text(m.error)},confirmButton={TextButton(onClick={m.error=""}) {Text("閉じる")}})
    }
}

@Composable
private fun Choice(label:String, value:String, items:Map<String,String>, change:(String)->Unit) {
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

@Composable
private fun Library(m: Mobile) {
    val tasks = m.tab=="tasks"
    val rows = m.home.rows(m.tab)
    val spaces = m.home.rows("workspaces").associate { it.text("id") to it.text("name") }
    val gap = when (m.home.text("density")) { "compact"->4.dp; "roomy"->18.dp; else->10.dp }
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
        } else item { Text("名前と指示は同期できます。記憶はこの端末に残ります。",style=MaterialTheme.typography.bodyMedium) }
        if (rows.isEmpty()) item { Text("該当する項目がありません",Modifier.padding(24.dp)) }
        items(rows,key={it.text("id")}) { row ->
            val done=row.text("status")=="completed"
            Card(onClick={m.edit(if(tasks)"task" else "bot",row.text("id"))},
                colors=CardDefaults.cardColors(containerColor=MaterialTheme.colorScheme.surface)) {
                Row(Modifier.fillMaxWidth().padding(8.dp,gap),verticalAlignment=Alignment.CenterVertically) {
                    if(tasks) Checkbox(done,{m.toggle(row)},Modifier.testTag("complete"))
                    else Icon(Icons.Default.AccountBox,null,Modifier.padding(10.dp))
                    Column(Modifier.weight(1f),verticalArrangement=Arrangement.spacedBy(4.dp)) {
                        Text(row.text(if(tasks)"title" else "name"),fontWeight=FontWeight.SemiBold)
                        val meta=if(tasks) listOfNotNull(status[row.text("status")],spaces[row.text("workspace")]?:"未分類",
                            row.text("due").ifEmpty{null},row.optInt("percent").takeIf{it>0}?.let{"$it%"}).joinToString("  ·  ")
                        else row.text("instructions").ifEmpty{"指示なし"}
                        Text(meta,style=MaterialTheme.typography.bodySmall,maxLines=2,overflow=TextOverflow.Ellipsis,
                            color=if(row.optBoolean("overdue"))MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant)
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
    val values = remember(form.text("kind"),form.text("id")) {
        mutableStateMapOf<String,String>().apply { original.keys().forEach { put(it,original.text(it)) } }
    }
    val list=rememberLazyListState()
    LaunchedEffect(form.strings("notes").size) {
        if(chat) {
            values["message"]=""
            list.scrollToItem(0)
        }
    }
    val picker=rememberLauncherForActivityResult(OpenDocument()) { uri ->
        if(uri!=null) m.importFile(uri,form.text("id"))
    }
    var attachment by rememberSaveable { mutableStateOf("") }
    val writer=rememberLauncherForActivityResult(CreateDocument("application/octet-stream")) { uri ->
        if(uri!=null && attachment.isNotEmpty()) m.exportFile(uri,attachment)
    }
    ModalBottomSheet(onDismissRequest={if(!m.busy)m.form=null},sheetState=rememberModalBottomSheetState(skipPartiallyExpanded=true)) {
        Row(Modifier.fillMaxWidth().padding(horizontal=20.dp),verticalAlignment=Alignment.CenterVertically) {
            Text(form.text("title"),Modifier.weight(1f),style=MaterialTheme.typography.titleLarge,fontWeight=FontWeight.Bold)
            TextButton(onClick={m.form=null},enabled=!m.busy){Text("閉じる")}
            if(form.text("kind")!="stats") Button(onClick={m.save(form,values.toMap())},enabled=!m.busy){Text(if(chat)"送信" else "保存")}
        }
        if(chat && m.busy) LinearProgressIndicator(modifier=Modifier.fillMaxWidth())
        LazyColumn(state=list,contentPadding=PaddingValues(20.dp),verticalArrangement=spaced,modifier=Modifier.imePadding()) {
            if(chat) {
                item { Text("指定した接続先に入力とこの会話の全文を送ります。bot の記憶は送りません。") }
                items(form.strings("notes").reversed()) { message ->
                    Card { SelectionContainer { Text(message,Modifier.fillMaxWidth().padding(14.dp)) } }
                }
            }
            items(form.rows("fields").filter { field ->
                when (field.text("id")) {
                    "weekdays" -> values["repeat"]=="week"
                    "every","from","at","repeat_ai" -> !values["repeat"].isNullOrEmpty()
                    else -> true
                }
            },key={it.text("id")}) { field ->
                val id=field.text("id")
                val value=values[id].orEmpty()
                val label=field.text("name")
                val options=field.rows("choices").associate { it.text("id") to it.text("name") }
                when (val input=field.text("input")) {
                    "choice" -> Choice(label,value,options) {values[id]=it}
                    "toggle" -> Column {
                        Row(verticalAlignment=Alignment.CenterVertically) {
                            Text(label,Modifier.weight(1f))
                            Switch(value=="true",{values[id]=it.toString()})
                        }
                        if(chat && id=="include" && value=="true") Text(form.text("instructions"))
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
            if(form.text("kind")=="task" && form.text("id").isNotEmpty()) {
                item { OutlinedButton(onClick={picker.launch(arrayOf("*/*"))}) {Text("ファイルを添付（すぐに保存）")} }
                items(form.rows("files")) { file ->
                    TextButton(onClick={attachment=file.text("id");writer.launch(file.text("name").substringAfterLast('/'))}) {Text(file.text("name"))}
                }
            }
            if(form.text("kind")=="task" && form.optJSONArray("notes")?.length()!=0) item { Text("コメントと履歴",fontWeight=FontWeight.SemiBold) }
            if(!chat) items(form.strings("notes")) { SelectionContainer { Text(it,style=MaterialTheme.typography.bodyMedium) } }
        }
    }
}

@Composable
private fun Tools(m: Mobile) {
    if(m.page=="ターミナル") {
        Terminal(m)
        return
    }
    val reader=rememberLauncherForActivityResult(OpenDocument()) { it?.let { m.importFile(it,null) } }
    val writer=rememberLauncherForActivityResult(CreateDocument("application/zip")) { it?.let { m.exportFile(it,null) } }
    LazyColumn(modifier=content,verticalArrangement=spaced,contentPadding=PaddingValues(16.dp)) {
        when(m.page) {
            "" -> {
                item { Button(onClick={m.edit("settings")},modifier=Modifier.fillMaxWidth().testTag("settings")) { Text("設定") } }
                item { OutlinedButton(onClick={m.edit("stats")},modifier=Modifier.fillMaxWidth()) {Text("統計")} }
                items(listOf("プロファイル","ワークスペース","担当者","ターミナル","タイマー","通知","定時タスク","bot ルーティン","AI ルール","インポートとエクスポート")) { name ->
                    Card(onClick={m.page=name},colors=CardDefaults.cardColors(containerColor=MaterialTheme.colorScheme.surface)) {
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
                    OutlinedButton(onClick={m.edit(kind,row.text("id"))},modifier=Modifier.fillMaxWidth()) {Text(row.text("name"))}
                }
            }
            "定時タスク","bot ルーティン","AI ルール" -> {
                val kind=when(m.page) {
                    "定時タスク" -> "schedule"
                    "bot ルーティン" -> "routine"
                    else -> "rule"
                }
                item {
                    Text("ZIP を PC に取り込むと、有効な設定がタスクの作成や AI の実行に使われます。")
                    Button(onClick={m.edit(kind)}) {Text(m.page+"を追加")}
                }
                items(m.home.rows(kind),key={it.text("id")}) { row ->
                    Card(onClick={m.edit(kind,row.text("id"))}) {
                        ListItem(headlineContent={Text(row.text("name"))},supportingContent={Text(row.text("detail"))})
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
                Text("PC 版の ZIP を新しいプロファイルで開きます。元のプロファイルはそのまま残ります。")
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
    LazyColumn(modifier=content,verticalArrangement=spaced,contentPadding=PaddingValues(16.dp)) {
        if(m.phase.isEmpty() && m.addresses.isEmpty()) {
            item {
                Text("同じネットワークで両端末の同期範囲をそろえ、片方で接続を待ちます。")
                Choice("同期範囲",m.scope,scopes) {m.scope=it}
                Text("タスクはタイトル・説明・状態・期限・主所属を共有します。bot は名前と指示だけが対象です。指示に秘密情報がないか確認してください。")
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
private fun Terminal(m: Mobile) {
    var host by remember { mutableStateOf("") }
    var user by remember { mutableStateOf("") }
    var key by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var input by remember { mutableStateOf("") }
    var hidden by remember { mutableStateOf(false) }
    val window=(androidx.compose.ui.platform.LocalContext.current as? Main)?.window
    DisposableEffect(window) {
        window?.addFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE)
        onDispose { window?.clearFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE) }
    }
    if(!m.terminal) {
        Column(content.verticalScroll(rememberScrollState()).padding(16.dp),verticalArrangement=spaced) {
            Text("PC の SSH に接続",style=MaterialTheme.typography.titleLarge)
            Text("同じ LAN の PC で確認した Ed25519 ホスト鍵の SHA256 指紋を入力します。パスワードは保存しません。画面を離れると切断します。")
            OutlinedTextField(host,{host=it},label={Text("IPv4 アドレスとポート")},singleLine=true,modifier=Modifier.fillMaxWidth())
            OutlinedTextField(key,{key=it},label={Text("SHA256 指紋")},modifier=Modifier.fillMaxWidth())
            OutlinedTextField(user,{user=it},label={Text("ユーザー名")},singleLine=true,modifier=Modifier.fillMaxWidth())
            OutlinedTextField(password,{password=it},singleLine=true,modifier=Modifier.fillMaxWidth(),label={Text("パスワード")},
                keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Password),visualTransformation=PasswordVisualTransformation())
            Button(onClick={m.ssh(host,user,password,key);password="";input=""},
                enabled=!m.busy && listOf(host,key,user,password).all{it.isNotEmpty()}) {Text("SSH で接続")}
        }
    } else {
        val ready=m.screen.optBoolean("ready")
        Column(content.padding(horizontal=12.dp)) {
            Row(verticalAlignment=Alignment.CenterVertically) {
                Text(if(ready) host else "接続中",Modifier.weight(1f),maxLines=1,overflow=TextOverflow.Ellipsis)
                TextButton(onClick={m.scroll(20)},enabled=m.screen.optInt("offset")<m.screen.optInt("history")) {Text("前へ")}
                TextButton(onClick={m.scroll(-20)},enabled=m.screen.optInt("offset")>0) {Text("次へ")}
                TextButton(onClick={m.cancel();input=""}) {Text("切断")}
            }
            Box(Modifier.fillMaxWidth().weight(1f).background(Color(0xff0f1115),RoundedCornerShape(12.dp))
                .padding(10.dp).verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState())) {
                SelectionContainer { Text(m.screen.text("text"),fontFamily=FontFamily.Monospace,fontSize=13.sp,
                    lineHeight=17.sp,color=Color(0xffd4d7dd),softWrap=false) }
            }
            LazyRow(horizontalArrangement=Arrangement.spacedBy(6.dp)) {
                listOf("Ctrl-C" to "\u0003","Tab" to "\t","Esc" to "\u001b","↑" to "\u001b[A","↓" to "\u001b[B",
                    "←" to "\u001b[D","→" to "\u001b[C","⌫" to "\u007f","Ctrl-D" to "\u0004").forEach { (name,key) ->
                    item { OutlinedButton(onClick={m.type(key)},enabled=ready) {Text(name)} }
                }
            }
            Row(verticalAlignment=Alignment.CenterVertically) {
                OutlinedTextField(input,{input=it},label={Text("入力")},enabled=ready,singleLine=true,
                    modifier=Modifier.weight(1f),keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Password,imeAction=ImeAction.Send),
                    visualTransformation=if(hidden)PasswordVisualTransformation() else VisualTransformation.None,
                    keyboardActions=KeyboardActions(onSend={m.type(input+"\r");input=""}))
                TextButton(onClick={hidden=!hidden}) {Text(if(hidden)"表示" else "隠す")}
                TextButton(onClick={m.type(input);input=""},enabled=ready && input.isNotEmpty()) {Text("送信")}
                Button(onClick={m.type(input+"\r");input=""},enabled=ready) {Text("Enter")}
            }
        }
    }
}
