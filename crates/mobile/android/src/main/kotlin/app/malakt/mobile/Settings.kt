@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
package app.malakt.mobile

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.*
import androidx.compose.ui.unit.*
import org.json.JSONObject
import kotlinx.coroutines.launch

@Composable
fun Settings(m:Mobile, source:JSONObject) {
    val host=LocalContext.current as Main
    val values=m.editorValues
    val pages=source.rows("pages")
    val groups=pages.flatMap { it.rows("sections") }
    val lock=source.optBoolean("openLock")
    var page by remember(source) {mutableStateOf(pages.firstOrNull {lock && it.text("id")=="Security"})}
    var section by remember(source) {mutableStateOf(groups.firstOrNull {lock && it.text("id")=="Lock"})}
    DisposableEffect(section) {
        m.sensitive=section?.text("id") in listOf("AccessKeys","AiModel","AiGithub")
        onDispose {m.sensitive=false}
    }
    var search by remember {mutableStateOf("")}
    var original by remember {mutableStateOf<Connection?>(null)}
    var config by remember {mutableStateOf<Connection?>(null)}
    var ready by remember {mutableStateOf(false)}
    var remove by remember {mutableStateOf(false)}
    var pending by remember {mutableStateOf<String?>(null)}
    var removalTarget by remember(source) {mutableStateOf<String?>(null)}
    val removals=values.filterKeys { it.startsWith("remove.saved-") }.values.sorted()
    val connection=config ?: Connection()
    val changed=config!=original || values.any { (key,value) -> source.getJSONObject("values").text(key)!=value }
    LaunchedEffect(source) {
        try {
            original=m.connections.read(m.profile)
            config=original
            ready=true
        } catch(e:Exception) {m.error=e.message.orEmpty()}
    }

    fun go(target:String) {
        m.closeEditor()
        when(target) {
            "" -> Unit
            "lock" -> m.background()
            "new" -> m.selectWindow()
            "bots","sync" -> m.navigate(target)
            else -> m.navigate("more",target)
        }
    }
    fun visit(target:String) { if(changed) pending=target else go(target) }
    fun save(target:String="",approvedRemoval:Boolean=false) {
        if(!approvedRemoval && removals.isNotEmpty()) {
            removalTarget=target
            return
        }
        try {
            if(config==null && (values["AiArrange"]=="true" || values["AiTrack"]=="true")) error("設定 → AI → モデル で接続先を登録してください")
            if(config!=original) {
                m.connections.write(m.profile,config)
                original=config
            }
            m.save(source,values.toMap()) { go(target) }
        } catch(e:Exception) { m.error=e.message.orEmpty() }
    }
    fun up() {
        when {
            section!=null -> section=null
            page!=null -> page=null
            search.isNotEmpty() -> search=""
            else -> visit("")
        }
    }
    if(remove) AlertDialog(onDismissRequest={remove=false},title={Text("接続と API キーを削除しますか？")},
        confirmButton={TextButton(onClick={remove=false;config=null;values["AiArrange"]="false";values["AiTrack"]="false"}) {Text("保存時に削除")}},
        dismissButton={TextButton(onClick={remove=false}) {Text("キャンセル")}})
    removalTarget?.let {target ->
        AlertDialog(onDismissRequest={removalTarget=null},title={Text("保存したテーマを削除しますか？")},
            text={Text(removals.joinToString("、")+" を削除します。現在の配色は引き続き使えます。")},
            confirmButton={TextButton(onClick={removalTarget=null;save(target,true)}) {Text("削除して保存",color=MaterialTheme.colorScheme.error)}},
            dismissButton={TextButton(onClick={removalTarget=null}) {Text("キャンセル")}})
    }
    pending?.let {target ->
        AlertDialog(onDismissRequest={pending=null},title={Text("未保存の変更があります")},
            confirmButton={Button(onClick={pending=null;save(target)}) {Text("保存して続ける")}},
            dismissButton={TextButton(onClick={pending=null;m.removeDraft(source);go(target)}) {Text("変更を破棄")}})
    }
    var fullEditor by remember(m.lowerEditor){mutableStateOf(!m.lowerEditor)}
    val keyboardOpen=WindowInsets.ime.getBottom(androidx.compose.ui.platform.LocalDensity.current)>0
    ModalBottomSheet(onDismissRequest={if(!m.busy) up()},sheetState=rememberModalBottomSheetState(skipPartiallyExpanded=true,
        confirmValueChange={it!=SheetValue.Hidden || (!m.busy && !changed && section==null && page==null && search.isBlank())})) {
        BackHandler { if(!m.busy) up() }
        Column(Modifier.fillMaxWidth().fillMaxHeight(if(fullEditor || keyboardOpen).96f else .5f).imePadding().padding(horizontal=20.dp)) {
            Text(section?.text("name") ?: page?.text("name") ?: "設定",style=MaterialTheme.typography.headlineSmall)
            Row(verticalAlignment=Alignment.CenterVertically){
                Text(m.profiles.text(m.profile),Modifier.weight(1f),style=MaterialTheme.typography.labelMedium)
                if(m.lowerEditor)TextButton(onClick={fullEditor=!fullEditor}){Text(if(fullEditor)"下半分" else "全体")}
            }
            val selected=section
            val category=page
            val displayed=when {
                selected!=null -> selected.rows("rows")
                category!=null -> category.rows("sections")
                search.isBlank() -> pages
                else -> groups.filter { group ->
                    (group.text("name")+" "+group.rows("rows").joinToString(" "){it.text("name")}).contains(search,true)
                }
            }
            key(category,selected,search) {
                LazyColumn(Modifier.weight(1f).testTag("settings-list"),verticalArrangement=Arrangement.spacedBy(m.rowGap(10)),contentPadding=PaddingValues(vertical=16.dp)) {
                    if(selected==null) items(displayed) { entry ->
                        val root=category==null && search.isBlank()
                        OutlinedButton(onClick={if(root) page=entry else section=entry},modifier=Modifier.fillMaxWidth().testTag("setting-"+entry.text("id"))) {
                            Text(entry.text("name"),Modifier.weight(1f))
                            Text("›")
                        }
                    } else {
                        when(selected.text("id")) {
                            "Lock" -> item {Text("起動、プロファイルの切り替え、バックグラウンド移行時にロックし、端末の画面ロックで解除します。")}
                            "Layout" -> item {
                                Row(verticalAlignment=Alignment.CenterVertically){
                                    Text("入力画面を下半分から開く",Modifier.weight(1f))
                                    Switch(m.lowerEditor,{m.changeHeight(it)})
                                }
                                Text("この端末ですぐに反映します。キーボードを開くと全体を表示します。")
                            }
                            "Backdrop" -> item {PhotoSetting(m)}
                            "AiCatch" -> item {Text("OS の通知は、アクセスを許可して「最近の通知」で取得したときに読み取ります。ルールに合うものだけを保存します。AI に送る前に下書きを確認できます。")}
                            "AiGithub" -> item {Text("定期チェックはアプリの使用中と、バックグラウンドの自動処理が許可されたときに実行します。AI への指示を入力すると、新着の件名とリポジトリ名、指示と適用ルールを設定した AI に送ります。")}
                            "NewWorkspace" -> item {Text("アイコンの自動選択では、新しいワークスペースの名前を設定した AI に送ります。")}
                            "AiBehavior" -> item {Text("オート実行では、アプリの使用中やバックグラウンド処理の実行時に、予定時刻を過ぎたルーティンの指示を送信します。自動処理を有効にすると、新しいタスクやコメント、メイン bot の指示と該当する AI ルールを設定した接続先へ送ります。")}
                            "AiModel" -> item {
                                Column(verticalArrangement=Arrangement.spacedBy(10.dp)) {
                                    val providers=source.rows("services").associate {it.text("url") to it.text("name")}
                                    val current=when {
                                        connection.cwd!=null -> "wss://"
                                        connection.endpoint.startsWith(localAgent) -> localAgent
                                        else -> connection.endpoint.takeIf {it in providers}.orEmpty()
                                    }
                                    Choice("サービス",current,providers+mapOf(localAgent to "ACP・端末内","wss://" to "ACP・WebSocket","" to "Chat Completions 互換")) {
                                        if(current!=it)config=when(it) {
                                            localAgent -> Connection(it,"default")
                                            "wss://" -> Connection(it,"default",cwd="/")
                                            Connection().endpoint -> Connection()
                                            else -> Connection(it,"")
                                        }
                                    }
                                    if(current==localAgent || current=="wss://") AgentConnection(m,connection){config=it}
                                    else {
                                        if(current.isEmpty()) OutlinedTextField(connection.endpoint,{config=connection.copy(endpoint=it,token="")},label={Text("サーバーの HTTPS URL")},singleLine=true,modifier=Modifier.fillMaxWidth())
                                        else Text(connection.endpoint,style=MaterialTheme.typography.bodySmall)
                                        if(connection.endpoint!=planEndpoint) OutlinedTextField(connection.token,{config=connection.copy(token=it)},label={Text("API キー")},visualTransformation=PasswordVisualTransformation(),
                                            keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Password),singleLine=true,modifier=Modifier.fillMaxWidth())
                                        OutlinedTextField(connection.model,{config=connection.copy(model=it)},label={Text("モデル")},singleLine=true,modifier=Modifier.fillMaxWidth())
                                    }
                                    Text("このプロファイル専用の接続情報です。端末内で暗号化して保存し、同期や ZIP に含めません。",style=MaterialTheme.typography.bodySmall)
                                    if(config!=null) TextButton(onClick={remove=true}) {Text("接続と API キーを削除")}
                                }
                            }
                        }
                        items(displayed) { field ->
                            val name=field.text("name")
                            val id=field.text("id")
                            if(field.text("input")!="action") Field(m,source,field)
                            else when(id) {
                                "LockOn" -> Row(verticalAlignment=Alignment.CenterVertically) {
                                    Text(name,Modifier.weight(1f))
                                    Switch(m.lockEnabled,{host.authenticate(it)})
                                }
                                "LockNow" -> Button(onClick={visit("lock")},enabled=m.lockEnabled) {Text(name)}
                                "AiService","AiServer","AiModel","AiKey","AiCustom","AiAgentShell" -> Unit
                                "AiBots" -> Column {
                                    source.rows("fields").firstOrNull {it.text("id")=="main"}?.let {Field(m,source,it)}
                                    Button(onClick={visit("bots")}) {Text("bot を追加・編集・会話")}
                                }
                                "Plugins","PluginFolders" -> PluginsScreen(m,id=="PluginFolders")
                                "Autostart" -> StartupSettings(m)
                                "AiChatGpt" -> PlanSettings(m)
                                "AiAccount","AutoUpdate" -> OnlineSettings(m,id=="AiAccount")
                                "McpHttp" -> HttpSettings(m)
                                "McpKeys","McpKeyless" -> AccessPanel(m,id=="McpKeyless")
                                "CalDav" -> CalDavSettings(m)
                                "BrowserData" -> ClearBrowser()
                                "Calendar","Reminders" -> if(name=="期限の通知を予約") AlertButton(m,changed) else CalendarPanel(m,name)
                                "Keys","PaneKeys" -> BindingSettings(m,id=="PaneKeys")
                                "Download0" -> FolderSetting(m)
                                else -> {
                                    val destination=mapOf("AiRules" to "AI ルール","AiSchedules" to "定時タスク","AiRoutines" to "bot ルーティン",
                                        "WorkspaceSettings" to "ワークスペース","People" to "担当者","NewWindow" to "new",
                                        "Timer" to "タイマー","Pomodoro" to "タイマー","Export" to "インポートとエクスポート",
                                        "Import" to "インポートとエクスポート","Devices" to "sync","AiCatchRecent" to "最近の外部通知","AiCatchRules" to "外部通知のルール")[id]
                                    if(destination==null) Text(name+"　PC 版で利用",style=MaterialTheme.typography.bodyMedium)
                                    else Button(onClick={visit(destination)}) {Text(name)}
                                }
                            }
                        }
                    }
                }
            }
            if(page==null && section==null) OutlinedTextField(search,{search=it},label={Text("設定を検索")},singleLine=true,modifier=Modifier.fillMaxWidth())
            Row(Modifier.fillMaxWidth().padding(vertical=10.dp),verticalAlignment=Alignment.CenterVertically) {
                TextButton(onClick={up()},enabled=!m.busy) {Text(if(page==null && section==null)"閉じる" else "戻る")}
                Spacer(Modifier.weight(1f))
                if(changed && config==original)TextButton(onClick={m.keepDraft()},enabled=!m.busy) {Text("後で続ける")}
                else if(changed)Text("未保存　")
                Button(onClick={save()},enabled=!m.busy && ready) {Text("保存")}
            }
        }
    }
}

@Composable
private fun AccessPanel(m:Mobile,rules:Boolean) {
    var name by remember {mutableStateOf("")}
    var read by remember {mutableStateOf(true)}
    var result by remember {mutableStateOf(JSONObject())}
    var command by remember {mutableStateOf("list")}
    var selected by remember {mutableStateOf("")}
    var confirm by remember {mutableStateOf(false)}
    LaunchedEffect(command) {
        if(command.isEmpty()) return@LaunchedEffect
        try {
            result=m.send(native("access").put("command",command).put("id",selected).put("read_only",read).put("name",name))
            name=""
        } catch(e:Exception) {m.error=e.message.orEmpty()}
        command=""
    }
    if(confirm) AlertDialog(onDismissRequest={confirm=false},title={Text(if(rules)"ルールを削除しますか？" else "キーを失効させますか？")},
        confirmButton={Button(onClick={confirm=false;command=if(rules)"remove_rule" else "revoke"}) {Text("続ける")}},
        dismissButton={TextButton(onClick={confirm=false}) {Text("キャンセル")}})
    Column {
        if(result.text("secret").isNotBlank()) SelectionContainer {Text("今回のみ表示します\n"+result.text("secret"))}
        result.rows(if(rules)"rules" else "keys").forEach { row ->
            Text(row.text("name")+" "+row.text("masked")+if(row.optBoolean("read_only"))" 読み取り専用" else " 読み書き")
            OutlinedButton(onClick={selected=row.text("id");confirm=true},enabled=command.isEmpty()) {Text(if(rules)"削除" else "失効")}
        }
        if(!rules) OutlinedTextField(name,{name=it},label={Text("名前")})
        Row(verticalAlignment=Alignment.CenterVertically) {
            Text("読み取り専用",Modifier.weight(1f))
            Switch(read,{read=it})
        }
        Button(onClick={command=if(rules)"add_rule" else "issue"},enabled=command.isEmpty() && (rules || name.isNotBlank())) {Text(if(rules)"ルールを追加" else "発行")}
    }
}

@Composable
private fun ClearBrowser(){
    val context=LocalContext.current
    var confirm by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf("") }
    Column {
        Button(onClick={confirm=true}) {Text("ブラウザのデータを消去")}
        Text(note)
    }
    if(confirm) AlertDialog(onDismissRequest={confirm=false},title={Text("すべてのプロファイルのアプリ内ブラウザから Cookie とキャッシュ、サイトデータを消去しますか？")},
        confirmButton={Button(onClick={
            confirm=false
            android.webkit.WebStorage.getInstance().deleteAllData()
            android.webkit.WebView(context).apply { clearCache(true); clearHistory(); clearFormData(); destroy() }
            android.webkit.CookieManager.getInstance().removeAllCookies {
                android.webkit.CookieManager.getInstance().flush()
                note="消去しました"
            }
        }) {Text("消去")}},dismissButton={TextButton(onClick={confirm=false}) {Text("キャンセル")}})
}

@Composable
private fun HttpSettings(m:Mobile) {
    var state by remember {mutableStateOf(JSONObject())}
    var port by remember {mutableStateOf("")}
    var fixed by remember {mutableStateOf(false)}
    var command by remember {mutableStateOf("status")}
    var note by remember {mutableStateOf("")}
    val context=LocalContext.current as Main
    DisposableEffect(context) {
        val observer=androidx.lifecycle.LifecycleEventObserver {_,event->
            if(event==androidx.lifecycle.Lifecycle.Event.ON_RESUME)command="status"
        }
        context.lifecycle.addObserver(observer)
        onDispose {context.lifecycle.removeObserver(observer)}
    }
    LaunchedEffect(command) {
        if(command.isEmpty() || m.locked) return@LaunchedEffect
        try {
            state=m.send(native("mcp").put("command",command).put("fixed",fixed).put("port",port.toIntOrNull() ?: 0).put("epoch",state.optLong("epoch")))
            port=state.text("port")
            fixed=state.optBoolean("fixed")
            note=""
        }catch(e:Exception){note=e.message.orEmpty()}
        command=""
    }
    Column {
        Text("HTTP 接続",style=MaterialTheme.typography.titleMedium)
        Text("同じ端末の MCP クライアントで Authorization に Bearer とアクセスキーをスペースで区切って指定します。キーなし接続を許可すると、端末内の他のアプリも接続できます。")
        Text("画面ロック、プロファイル変更、バックグラウンドへの移動で停止します。")
        if(state.text("url").isEmpty()) {
            Row(verticalAlignment=Alignment.CenterVertically) {
                Text("ポートを固定",Modifier.weight(1f))
                Switch(fixed,{fixed=it})
            }
            OutlinedTextField(port,{port=it},label={Text("優先ポート")},keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Number),singleLine=true)
            Button(onClick={command="start"},enabled=command.isEmpty() && (port.toIntOrNull() ?: 0) in 1..65535){Text("起動")}
        }else{
            SelectionContainer { Text(state.text("url")) }
            TextButton(onClick={
                val server=JSONObject().put("type","http").put("url",state.text("url"))
                    .put("headers",JSONObject().put("Authorization","Bearer <ACCESS_KEY>"))
                val config=JSONObject().put("mcpServers",JSONObject().put("malakt",server))
                context.getSystemService(android.content.ClipboardManager::class.java)
                    .setPrimaryClip(android.content.ClipData.newPlainText("MCP",config.toString(2)))
                note="設定例をコピーしました。<ACCESS_KEY> を発行したキーで置き換えてください。"
            }){Text("クライアント設定をコピー")}
            Button(onClick={command="stop"},enabled=command.isEmpty()){Text("停止")}
        }
        Text(note)
    }
}

@Composable
private fun OnlineSettings(m:Mobile,github:Boolean) {
    val context=LocalContext.current
    val target=m.profile
    val key="github.$target"
    val jobs=m.home.optJSONObject("jobs") ?: JSONObject()
    var enabled by remember {mutableStateOf(jobs.optBoolean("refresh"))}
    var token by remember {mutableStateOf("")}
    var account by remember {mutableStateOf("")}
    var command by remember {mutableStateOf("")}
    var response by remember {mutableStateOf(JSONObject())}
    var note by remember {mutableStateOf("")}
    var remove by remember {mutableStateOf(false)}
    LaunchedEffect(target) {
        if(github)try {account=m.connections.read(key)?.model.orEmpty()}catch(e:Exception){note=e.message.orEmpty()}
    }
    LaunchedEffect(command) {
        if(command.isEmpty() || m.locked) return@LaunchedEffect
        try {
            if(command=="remove") {
                m.connections.write(key,null)
                token="";account="";note="接続を削除しました";response=JSONObject()
                return@LaunchedEffect
            }
            val values=JSONObject().put("enabled",(!enabled).toString())
            if(github)values.put("github",token.ifEmpty {m.connections.read(key)?.token.orEmpty()})
            val result=m.send(native("job").put("command",command).put("values",values),target)
            if(m.locked || target!=m.profile) return@LaunchedEffect
            if(command=="release_auto"){enabled=result.optBoolean("refresh");m.refresh();return@LaunchedEffect}
            if(github) {
                if(token.isNotEmpty())m.connections.write(key,Connection("https://api.github.com",result.text("account"),token))
                account=result.text("account");token=""
            }
            note=result.text("message")
            response=result
        } catch(e:Exception){note=e.message.orEmpty()}finally{command=""}
    }
    if(remove)AlertDialog(onDismissRequest={remove=false},title={Text("接続を削除しますか？")},
        confirmButton={Button(onClick={command="remove";remove=false}){Text("削除")}},
        dismissButton={TextButton(onClick={remove=false}){Text("キャンセル")}})
    Column(verticalArrangement=Arrangement.spacedBy(6.dp)) {
        if(github) {
            Text("GitHub　"+account,style=MaterialTheme.typography.titleMedium)
            Text("通知を読み取れるアクセストークンを入力してください。認証情報はこの端末で暗号化し、同期しません。")
            OutlinedTextField(token,{token=it},label={Text("アクセストークン")},singleLine=true,enabled=command.isEmpty(),
                keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Password),visualTransformation=PasswordVisualTransformation())
            Button(onClick={command="github"},enabled=command.isEmpty() && (token.isNotEmpty()||account.isNotEmpty())) {Text(if(token.isEmpty())"今すぐ確認" else "確認して保存")}
            if(account.isNotEmpty())TextButton(onClick={remove=true},enabled=command.isEmpty()){Text("接続を削除")}
        }else{
            Text("アプリの使用中に1日1回、公開版を確認します。インストールは配布ページから行います。")
            Row(verticalAlignment=Alignment.CenterVertically) {
                Text("自動で確認",Modifier.weight(1f))
                Switch(enabled,{command="release_auto"},enabled=command.isEmpty())
            }
            Button(onClick={command="release"},enabled=command.isEmpty()){Text("今すぐ確認")}
            TextButton(onClick={try {
                context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW,android.net.Uri.parse(jobs.text("releases"))))
            } catch(e:Exception){note=e.message.orEmpty()}}) { Text("配布ページを開く") }
        }
        if(command.isNotEmpty())LinearProgressIndicator(Modifier.fillMaxWidth())
        Text(note)
        response.rows("rows").forEach { row->
            Text(row.text("repo"),style=MaterialTheme.typography.bodySmall)
            SelectionContainer {Text(row.text("name"))}
        }
    }
}

@Composable
private fun AgentConnection(m:Mobile,connection:Connection,change:(Connection)->Unit) {
    val scope=rememberCoroutineScope()
    var programs by remember {mutableStateOf(false)}
    var checking by remember {mutableStateOf(false)}
    var note by remember(connection) {mutableStateOf("")}
    var models by remember(connection.endpoint,connection.cwd,connection.token) {mutableStateOf(emptyList<String>())}
    val selection by rememberUpdatedState(connection)
    if(connection.cwd==null) {
        Text("シェル　WASI・"+connection.endpoint.removePrefix(localAgent).substringBefore('/').ifEmpty {"未選択"})
        OutlinedButton(onClick={programs=true}) {Text("選択・追加")}
        if(programs) Programs(m,{programs=false},agent=true) {row->
            change(Connection(localAgent+row.text("id")+"/"+row.text("hash"),"default"))
            programs=false
        }
        Text("ACP v1 に対応する WASI を端末内で実行します。PC・通信・API キーは不要です。")
    } else {
        OutlinedTextField(connection.endpoint,{change(connection.copy(endpoint=it,token=""))},label={Text("サーバーの WSS URL")},keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Uri),singleLine=true,modifier=Modifier.fillMaxWidth())
        Text("シェル　サーバーで管理")
        OutlinedTextField(connection.cwd,{change(connection.copy(cwd=it))},label={Text("サーバーの作業フォルダ")},singleLine=true,modifier=Modifier.fillMaxWidth())
        OutlinedTextField(connection.token,{change(connection.copy(token=it))},label={Text("Bearer トークン（任意）")},visualTransformation=PasswordVisualTransformation(),
            keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Password),singleLine=true,modifier=Modifier.fillMaxWidth())
        Text("WebSocket 対応の ACP サーバーに会話を送ります。サーバー側で行える操作を確認してください。")
    }
    OutlinedButton(enabled=!checking && connection.endpoint!=localAgent,onClick={
        val target=m.profile
        checking=true
        note=""
        scope.launch {
            try {
                connection.validate()
                val reply=m.send(native("acp").put("values",connection.json()),target)
                if(!m.locked && m.profile==target && selection==connection) {
                    models=reply.strings("models")
                    note="接続できました　"+reply.text("current")
                    reply.text("acpUsage").takeIf {it.isNotBlank()}?.let {note+="\n"+it}
                    val levels=reply.strings("efforts")
                    if(levels.isNotEmpty())note+="\n考える深さ　"+levels.joinToString(" / ")
                }
            }catch(e:Exception) {
                if(selection==connection)note=e.message.orEmpty()
            }finally {checking=false}
        }
    }) { Text(if(checking)"確認中…" else "接続を確認・モデルを取得") }
    if(note.isNotEmpty()) Text(note)
    if(models.isNotEmpty())Choice("利用可能なモデル",connection.model,(listOf("default")+models).associateWith{it}) {change(connection.copy(model=it))}
    else OutlinedTextField(connection.model,{change(connection.copy(model=it))},label={Text("モデル")},singleLine=true,modifier=Modifier.fillMaxWidth())
    Text("default でエージェントの標準モデルを使います。端末のファイルやシェルの使用要求は拒否します。",style=MaterialTheme.typography.bodySmall)
}
