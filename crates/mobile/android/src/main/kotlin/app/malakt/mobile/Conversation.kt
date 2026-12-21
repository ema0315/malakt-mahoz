@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
package app.malakt.mobile

import androidx.activity.compose.*
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.*
import org.json.JSONObject

@Composable
fun ConversationHistory(m:Mobile,current:String,actor:String,open:(String,String?)->Unit){
    var text by remember{mutableStateOf("")}
    var filter by remember{mutableStateOf("")}
    var deletion by remember{mutableStateOf<JSONObject?>(null)}
    val rows=m.home.rows("chats").filter{
        (filter.isEmpty() || filter==it.text("bot")) && (it.text("title")+" "+it.text("preview")).contains(text,true)
    }
    Column(Modifier.fillMaxSize().padding(12.dp),verticalArrangement=Arrangement.spacedBy(10.dp)){
        Row(verticalAlignment=Alignment.CenterVertically){
            OutlinedTextField(text,{text=it},singleLine=true,label={Text("検索")},modifier=Modifier.weight(1f))
            IconButton(onClick={open(filter.ifBlank{actor.ifBlank{m.home.text("mainBotId")}},null)}) {Icon(Icons.Default.Add,"新しい会話")}
        }
        LazyRow(horizontalArrangement=Arrangement.spacedBy(6.dp)){
            items(m.home.rows("bots")) {bot->
                val id=bot.text("id")
                Column(Modifier.width(76.dp).background(if(id==filter)MaterialTheme.colorScheme.secondaryContainer else androidx.compose.ui.graphics.Color.Transparent,RoundedCornerShape(14.dp))
                    .clickable{filter=if(id==filter)"" else id}.padding(6.dp),horizontalAlignment=Alignment.CenterHorizontally){
                    Box {
                        BotBadge(bot,MaterialTheme.colorScheme.primary,m.isRunning(id),40)
                        if(id==m.home.text("mainBotId")) Icon(Icons.Default.Star,null,Modifier.align(Alignment.BottomEnd).size(14.dp),tint=androidx.compose.ui.graphics.Color(0xffefa329))
                    }
                    Text(bot.text("name"),style=MaterialTheme.typography.bodySmall,maxLines=1)
                }
            }
        }
        if(rows.isEmpty())Text(if(text.isEmpty())"会話はまだありません" else "見つかりません",Modifier.align(Alignment.CenterHorizontally).padding(top=32.dp))
        LazyColumn(Modifier.weight(1f)){
            items(rows,key={it.text("id")}){item->
                val id=item.text("id")
                ListItem(headlineContent={Text(item.text("title"),maxLines=1)},supportingContent={Text(item.text("preview"),maxLines=2)},
                    colors=ListItemDefaults.colors(containerColor=if(current==id)MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface),
                    trailingContent={IconButton(onClick={deletion=item}){Icon(Icons.Default.Delete,"会話を消す")}},
                    modifier=Modifier.clickable{open(item.text("bot"),id)})
            }
        }
    }
    deletion?.let {entry->
        AlertDialog(onDismissRequest={deletion=null},title={Text("会話を消しますか？")},text={Text(entry.text("title")+" の会話履歴は復元できません。")},
            confirmButton={TextButton(onClick={deletion=null;m.deleteChat(entry)}){Text("消す")}},
            dismissButton={TextButton(onClick={deletion=null}){Text("キャンセル")}})
    }
}

@Composable
private fun ChatBar(m:Mobile,form:JSONObject,leave:(()->Unit)->Unit){
    val values=m.editorValues
    val services=m.home.rows("services")
    val service=services.firstOrNull{it.text("id")==values["provider"]}
    val model=values["model"].orEmpty()
    val id=service?.text("id").orEmpty()
    val url=values["endpoint"].orEmpty()
    val key=m.profile+"."+id+"."+url
    val list=m.modelCache[key] ?: service?.rows("models").orEmpty()
    val models=if(model.isBlank() || list.any{it.text("id")==model})list else list+JSONObject().put("id",model).put("name",if(model=="default")"エージェントの標準" else model).put("group","選択中")
    var effort by remember{mutableStateOf(false)}
    val scope=rememberCoroutineScope()
    var note by remember(key){mutableStateOf("")}
    val profile=m.profile
    val acp=url.startsWith("wss:") || url.startsWith(localAgent)
    fun fetch(){
        if(service==null || url.isBlank())return
        scope.launch {
            try {
                val config=m.connections.choice(profile,services,m.connections.read(profile),service)
                if(config.endpoint!=url)return@launch
                val reply=m.send(native(if(acp)"acp" else "models").put("values",config.json().put("provider",id)),profile)
                if(m.locked || m.profile!=profile || values["endpoint"]!=url)return@launch
                m.modelCache[key]=if(acp)(listOf("default")+reply.strings("models")).distinct().map{
                    JSONObject().put("id",it).put("name",if(it=="default")"エージェントの標準" else it).put("group","利用可能なモデル")
                }else reply.rows("models")
                note=""
            }catch(e:CancellationException){throw e}
            catch(e:Exception){note="モデル一覧を取得できませんでした"}
        }
    }
    Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically) {
        Box(Modifier.weight(1f)){
            ModelPicker(id,services,services=true,compact=true){next->
                val row=services.first{it.text("id")==next}
                try {
                    val old=m.connections.read(m.profile)
                    val config=m.connections.choice(m.profile,services,old,row)
                    if(config!=old && m.connections.read("option.$next.${m.profile}")==null)leave {m.edit("settings",aiSettings=true,service=next)}
                    else {
                        values["endpoint"]=config.endpoint
                        values["provider"]=next
                        values["token"]=""
                        values["model"]=config.model
                        values["selectedModel"]="true"
                        values["acpAgent"]="profile"
                    }
                }catch(e:Exception){m.error=e.message.orEmpty()}
            }
        }
        Box(Modifier.weight(1.45f)){
            ModelPicker(model,models,compact=true,allowCustom=service?.text("kind")=="custom",onOpen={if(!acp)fetch()}){
                values["model"]=it;values["selectedModel"]="true"
            }
        }
        Box{
            val level=values["effort"] ?: m.home.text("effort")
            TextButton(onClick={effort=true}){Text(if(level.isEmpty() || level=="default")"標準 ⌄" else "$level ⌄")}
            DropdownMenu(expanded=effort,onDismissRequest={effort=false}){
                listOf("default","low","medium","high","xhigh","max").forEach{v->
                    DropdownMenuItem(text={Text(if(v=="default")"標準" else v)},onClick={values["effort"]=v;effort=false})
                }
            }
        }
    }
    if(note.isNotEmpty() || acp && m.modelCache[key]==null)TextButton(onClick={fetch()}){Text(note.ifBlank{"接続を確認・モデルを取得"})}
}

@Composable
fun NativeConversation(m:Mobile,form:JSONObject,browse:()->Unit) {
    val actor=form.text("bot")
    val bot=m.home.rows("bots").firstOrNull{it.text("id")==actor} ?: JSONObject()
    val values=m.editorValues
    val message=values["message"].orEmpty()
    val id=form.text("id")
    val active=m.isRunning(actor)
    var next by remember(id){mutableStateOf<(() -> Unit)?>(null)}
    var history by remember(id){mutableStateOf(false)}
    var menu by remember{mutableStateOf(false)}
    var bots by remember{mutableStateOf(false)}
    var panel by remember(id){mutableStateOf("")}
    val historyItems=form.rows("history")
    val context=LocalContext.current
    fun leave(action:()->Unit){
        if(m.busy)return
        if(message.isBlank() || message==form.getJSONObject("values").text("message")) action() else next=action
    }
    fun open(botId:String,chatId:String?=null){
        history=false
        if(id!=chatId)leave{m.conversation(botId,chatId)}
    }
    val file=rememberLauncherForActivityResult(OpenDocument()){uri->
        if(uri!=null && m.form===form && !m.locked)try{
            val bytes=context.contentResolver.openInputStream(uri)!!.use{input->
                val buffer=java.io.ByteArrayOutputStream()
                val part=ByteArray(8192)
                while(true) {
                    val n=input.read(part)
                    if(n<0)break
                    require(buffer.size()+n<=131072)
                    buffer.write(part,0,n)
                }
                buffer.toByteArray()
            }
            values["message"]=message+"\n"+bytes.decodeToString(throwOnInvalidSequence=true)
        }catch(_:Exception){m.error="128 KB 以内の UTF-8 テキストを選んでください"}
    }
    ModalBottomSheet(onDismissRequest={if(history)history=false else leave {m.closeEditor()}},dragHandle=null,
        sheetState=rememberModalBottomSheetState(skipPartiallyExpanded=true,confirmValueChange={it!=SheetValue.Hidden || !m.busy && message.isEmpty() && !history})){
        BackHandler { if(history)history=false else leave{m.closeEditor()} }
        Column(Modifier.fillMaxWidth().fillMaxHeight(.97f).imePadding()){
            Row(Modifier.fillMaxWidth().padding(6.dp),verticalAlignment=Alignment.CenterVertically){
                IconButton(onClick={history=!history},modifier=Modifier.testTag("chat-history")){Icon(Icons.Default.List,"会話履歴")}
                Spacer(Modifier.weight(.4f))
                Box(Modifier.weight(1.8f)){
                    TextButton(onClick={bots=true}){
                        BotBadge(bot,MaterialTheme.colorScheme.primary,active,24)
                        Text(form.text("title")+" ⌄",maxLines=1,overflow=TextOverflow.Ellipsis)
                    }
                    DropdownMenu(expanded=bots,onDismissRequest={bots=false}){
                        m.home.rows("bots").forEach{row->
                            DropdownMenuItem(text={Text(row.text("name"))},onClick={bots=false;open(row.text("id"))})
                        }
                        DropdownMenuItem(text={Text("bot を追加")},onClick={bots=false;leave{m.edit("bot")}})
                        DropdownMenuItem(text={Text("bot を編集")},onClick={bots=false;leave{m.edit("bot",actor)}})
                    }
                }
                IconButton(onClick={open(actor)}){Icon(Icons.Default.Add,"新しい会話")}
                Box{
                    IconButton(onClick={menu=true}){Icon(Icons.Default.MoreVert,"会話の操作")}
                    DropdownMenu(expanded=menu,onDismissRequest={menu=false}){
                        DropdownMenuItem(text={Text("設定")},onClick={menu=false;leave{m.edit("settings",aiSettings=true)}})
                        DropdownMenuItem(text={Text("今回の送信設定")},onClick={menu=false;panel="options"})
                        DropdownMenuItem(text={Text("シェルを開く")},onClick={menu=false;leave{m.closeEditor();m.navigate("more","ターミナル")}})
                        DropdownMenuItem(text={Text("別ウィンドウで開く")},onClick={menu=false;leave{
                            m.closeEditor();m.selectWindow(pane=JSONObject().put("name",form.text("title")).put("bot",actor).put("chat",id).put("tab","bots").put("workspace",m.workspace))
                        }})
                        DropdownMenuItem(text={Text("AI の実行履歴")},onClick={menu=false;panel="runs"})
                        historyItems.lastOrNull {it.text("k")=="assistant"}?.let{reply->
                            DropdownMenuItem(text={Text("回答からアーティファクトを作る")},onClick={menu=false;leave{m.edit("artifact",draft=reply.text("t"))}})
                        }
                        DropdownMenuItem(text={Text("会話の背景・吹き出しを編集")},onClick={menu=false;leave{m.edit("bot",actor)}})
                        if(message.isNotEmpty() && form.text("routine").isBlank())DropdownMenuItem(text={Text("後で続ける")},onClick={menu=false;m.keepDraft()})
                        if(m.drafts.any{it.source===form})DropdownMenuItem(text={Text("この下書きを破棄")},onClick={menu=false;panel="draft"})
                    }
                }
                TextButton(onClick={leave{m.closeEditor()}}){Text("閉じる")}
            }
            Box(Modifier.fillMaxSize().pointerInput(id) {
                var distance=0f
                detectHorizontalDragGestures(onDragStart={distance=0f},onDragEnd={
                    if(kotlin.math.abs(distance)>size.width*.2f && !m.busy)history=distance>0
                }){_,delta->distance+=delta}
            }){
                Column(Modifier.fillMaxSize()){
                    Box(Modifier.weight(1f).fillMaxWidth()){
                        form.optJSONObject("look")?.rows("layers")?.forEach{ChatLayer(it,Modifier.matchParentSize())}
                        val scroll=rememberScrollState()
                        LaunchedEffect(scroll.maxValue,historyItems.size,active){scroll.scrollTo(scroll.maxValue)}
                        Column(Modifier.fillMaxWidth().verticalScroll(scroll).padding(12.dp),horizontalAlignment=Alignment.CenterHorizontally){
                            if(historyItems.isEmpty() && !active) {
                                Spacer(Modifier.height(32.dp))
                                Surface(shape=RoundedCornerShape(24.dp),color=MaterialTheme.colorScheme.surface.copy(alpha=.82f)){
                                    Column(Modifier.padding(16.dp),horizontalAlignment=Alignment.CenterHorizontally){
                                        BotBadge(bot,botColors[bot.text("color")] ?: MaterialTheme.colorScheme.primary,false,64)
                                        TextButton(onClick={leave{m.edit("bot",actor)}}){Text(form.text("title"))}
                                        if(values["endpoint"].isNullOrEmpty()) OutlinedButton(onClick={leave{m.edit("settings",aiSettings=true)}}){Text("接続先を設定")}
                                    }
                                }
                            } else Transcript(form)
                            if(active) {Text(message);LinearProgressIndicator()}
                            if(form.text("result").isNotEmpty())SelectionContainer{Text(form.text("result"),fontFamily=m.monoFont())}
                        }
                    }
                    if(form.text("acpUsage").isNotEmpty())TextButton(onClick={panel="usage"}){Text("ACP 使用状況　"+form.text("acpUsage").lineSequence().first(),maxLines=1)}
                    val pending=form.optJSONObject("pending")
                    if(pending!=null)ProposalReview(m,form,pending)
                    val flags=form.rows("fields").filter{it.text("input")=="toggle" && values[it.text("id")]=="true"}
                    if(flags.isNotEmpty())TextButton(onClick={panel="options"}){Text(flags.joinToString(" · "){it.text("name")},maxLines=2,style=MaterialTheme.typography.labelSmall)}
                    Row(Modifier.padding(horizontal=8.dp),verticalAlignment=Alignment.CenterVertically) {
                        IconButton(onClick={file.launch(arrayOf("text/*","application/json"))},enabled=!m.busy){Icon(Icons.Default.Add,"テキストファイルを添付")}
                        OutlinedTextField(message,{values["message"]=it},placeholder={Text(form.text("title")+" に聞く")},maxLines=5,shape=RoundedCornerShape(26.dp),enabled=!m.busy,modifier=Modifier.weight(1f).testTag("chat-message"))
                        Button(onClick={m.save(form,values.toMap())},enabled=!m.busy && message.isNotBlank() && pending==null && !values["endpoint"].isNullOrBlank(),contentPadding=PaddingValues(10.dp),shape=CircleShape){Text("送信")}
                    }
                    Row(verticalAlignment=Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)){ChatBar(m,form,::leave)}
                        IconButton(onClick={panel="options"},enabled=!m.busy){Icon(Icons.Default.Settings,"今回の送信設定")}
                    }
                }
                if(history)Box(Modifier.fillMaxSize().background(androidx.compose.ui.graphics.Color.Black.copy(alpha=.28f)).clickable{history=false})
                androidx.compose.animation.AnimatedVisibility(visible=history,enter=androidx.compose.animation.slideInHorizontally{-it},exit=androidx.compose.animation.slideOutHorizontally{-it}){
                    Surface(Modifier.fillMaxHeight().fillMaxWidth(.82f)) {ConversationHistory(m,id,actor,::open)}
                }
            }
        }
        if(panel=="options" || panel=="runs")ModalBottomSheet(onDismissRequest={panel=""},sheetState=rememberModalBottomSheetState(skipPartiallyExpanded=true)){
            TextButton(onClick={panel=""}){Text("完了")}
            LazyColumn(Modifier.fillMaxWidth().imePadding(),contentPadding=PaddingValues(16.dp),verticalArrangement=Arrangement.spacedBy(10.dp)){
                if(panel=="runs"){
                    item{Text("AI の実行履歴",style=MaterialTheme.typography.titleLarge)}
                    items(m.home.rows("chats")){row->
                        ListItem(headlineContent={Text(row.text("title"))},supportingContent={Text(row.text("model")+"  "+row.text("elapsed")+" ms")},modifier=Modifier.clickable{panel="";open(row.text("bot"),row.text("id"))})
                    }
                }else{
                    item{Text("入力と会話の全文を指定した接続先に送ります。bot の記憶は送りません。")}
                    if(values["provider"]=="chatgpt")item{
                        TextButton(onClick={values.remove("provider");values["endpoint"]="";values["token"]=""}){Text("今回だけ別の接続先を指定")}
                    }
                    items(form.rows("fields").filter{field->
                        when(field.text("id")){
                            "message"->false
                            "model"->values["provider"].isNullOrEmpty()
                            "endpoint"->values["provider"]!="chatgpt"
                            "token"->values["provider"]!="chatgpt" && values["endpoint"]?.startsWith(localAgent)!=true
                            "acpAgent"->values["endpoint"]?.startsWith(localAgent)==true
                            else ->true
                        }
                    }){Field(m,form,it)}
                    item{ChatCommands(m)}
                    val jobs=m.home.optJSONObject("jobs")
                    if(jobs?.optBoolean("links")==true || jobs?.optBoolean("slack")==true)item {
                        TextButton(onClick={panel="";browse()}){Text("ブラウザで開いてメッセージに引用")}
                    }
                }
            }
        }
        if(panel=="usage")AlertDialog(onDismissRequest={panel=""},title={Text("ACP 使用状況")},text={Text(form.text("acpUsage"))},confirmButton={TextButton(onClick={panel=""}){Text("閉じる")}})
        if(panel=="draft")AlertDialog(onDismissRequest={panel=""},title={Text("下書きを破棄しますか？")},confirmButton={TextButton(onClick={panel="";m.removeDraft(form)}){Text("破棄する")}},dismissButton={TextButton(onClick={panel=""}){Text("キャンセル")}})
        next?.let{action->
            AlertDialog(onDismissRequest={next=null},title={Text("メッセージが未送信です")},text={Text("破棄すると、入力中のメッセージは失われます。")},
                confirmButton={if(form.text("routine").isEmpty())TextButton(onClick={m.keepDraft(false);next=null;if(m.error.isEmpty())action()}){Text("下書きに残す")}},
                dismissButton={Column{TextButton(onClick={next=null}){Text("編集に戻る")};TextButton(onClick={next=null;action()}){Text("破棄して続ける")}}})
        }
    }
}
