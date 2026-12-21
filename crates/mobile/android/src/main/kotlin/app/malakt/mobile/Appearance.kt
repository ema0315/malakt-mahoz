package app.malakt.mobile

import android.graphics.BitmapFactory
import androidx.compose.animation.core.*
import androidx.compose.ui.geometry.Offset
import kotlin.math.*
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import kotlinx.coroutines.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import org.json.JSONObject

fun JSONObject.color(key:String,default:Color)=text(key).toColor(default)
fun String.toColor(default:Color)=runCatching { Color(android.graphics.Color.parseColor(this)) }.getOrDefault(default)

@Composable
fun Scene(look:JSONObject,dark:Boolean,photo:String="") {
    val scene=look.text("scene")
    val mode=if(dark)"dark" else "light"
    val context=LocalContext.current
    val custom=remember(photo) { if(photo.isEmpty())null else BitmapFactory.decodeFile(photo)?.asImageBitmap() }
    if(custom!=null){
        Image(custom,null,Modifier.fillMaxSize().blur((look.optInt("blur",0)/3).dp)
            .alpha((look.optInt("clear",40)/100f).coerceIn(0f,1f)),contentScale=ContentScale.Crop)
    }else if(scene in listOf("sky","forest","dusk")) {
        val bitmap=remember(scene,mode) {
            context.assets.open("$scene-$mode.jpg").use { BitmapFactory.decodeStream(it).asImageBitmap() }
        }
        Image(bitmap,null,Modifier.fillMaxSize().blur((look.optInt("blur",0)/3).dp)
            .alpha((look.optInt("clear",40)/100f).coerceIn(0f,1f)),contentScale=ContentScale.Crop)
    }
}

@Composable
fun ThemeStrip(values:MutableMap<String,String>,options:List<JSONObject>) {
    LazyRow(horizontalArrangement=Arrangement.spacedBy(8.dp)) {
        items(options) { option ->
            val palette=option.getJSONObject("palette")
            val id=option.text("id")
            val inputs=option.optJSONObject("values")
            val mode=if(inputs?.text("theme")=="dark")"dark" else "light"
            val shape=RoundedCornerShape(14.dp)
            Column(Modifier.width(144.dp).clip(shape)
                .border(2.dp,if(values["preset"]==id) MaterialTheme.colorScheme.primary else Color.Transparent,shape)
                .clickable {
                    if(inputs!=null) {
                        inputs.keys().forEach {values[it]=inputs.text(it)}
                        values["preset"]=id
                    }
                }.padding(6.dp)) {
                Box(Modifier.fillMaxWidth().height(84.dp).clip(shape).background(palette.color(mode,if(mode=="dark") Color.DarkGray else Color.White))) {
                    Scene(palette,mode=="dark")
                    Text("Aa",Modifier.padding(14.dp),style=MaterialTheme.typography.headlineSmall,color=palette.color("accent",MaterialTheme.colorScheme.primary))
                }
                Text(option.text("name"),Modifier.padding(4.dp))
            }
        }
    }
    val saved=options.filter { it.text("id").startsWith("saved-") }
    if(saved.isNotEmpty()) {
        var expanded by remember {mutableStateOf(false)}
        TextButton(onClick={expanded=!expanded}) {Text(if(expanded)"管理を閉じる" else "保存したテーマを管理")}
        if(expanded) saved.forEach { option ->
            val name=option.text("name")
            val rename="rename."+option.text("id")
            val remove="remove."+option.text("id")
            if(remove in values) {
                Text("保存時に削除　"+name)
                TextButton(onClick={values.remove(remove)}) {Text("削除を取り消す")}
            } else {
                OutlinedTextField(values[rename] ?: name,{
                    if(it==name) values.remove(rename) else values[rename]=it
                },label={Text("テーマの名前")},singleLine=true,modifier=Modifier.fillMaxWidth())
                TextButton(onClick={values[remove]=name}) {Text("削除する",color=MaterialTheme.colorScheme.error)}
            }
        }
    }
}

@Composable
fun Transcript(source:JSONObject) {
    val look=source.optJSONObject("look") ?: JSONObject()
    val dark=MaterialTheme.colorScheme.background.luminance()<.5f
    Box(Modifier.fillMaxWidth().heightIn(min=90.dp).clip(RoundedCornerShape(16.dp))) {
        Column(Modifier.fillMaxWidth().padding(12.dp),verticalArrangement=Arrangement.spacedBy(8.dp)) {
        source.rows("history").forEach {row ->
            val me=row.text("k")=="user"
            val style=look.optJSONObject((if(me)"me" else "bot")+(if(dark)"Dark" else "Light")) ?: JSONObject()
            val fill=style.color("fill",if(me) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface)
            Surface(Modifier.align(if(me)Alignment.End else Alignment.Start),shape=RoundedCornerShape(16.dp),
                border=if(style.text("border").isNotEmpty())BorderStroke(1.dp,style.color("border",Color.Transparent)) else null,
                color=fill.copy(alpha=style.optDouble("alpha",1.0).toFloat().coerceIn(0f,1f)),contentColor=style.color("text",if(me) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface)) {
                SelectionContainer {Text(row.text("t"),Modifier.padding(12.dp))}
            }
        }
        }
    }
}

@Composable
fun Profiles(m:Mobile) {
    var expanded by remember {mutableStateOf(false)}
    IconButton(onClick={expanded=true},enabled=!m.busy) {Icon(Icons.Default.AccountCircle,"プロファイル")}
    DropdownMenu(expanded=expanded,onDismissRequest={expanded=false}) {
        m.profiles.keys().forEach {key ->
            DropdownMenuItem(text={Text((if(key==m.profile)"✓ " else "")+m.profiles.text(key))},onClick={
                expanded=false
                if(key!=m.profile) m.chooseProfile(key,m.profiles.text(key))
            })
        }
        DropdownMenuItem(text={Text("プロファイルを追加")},onClick={expanded=false;m.navigate("more","プロファイル")})
        DropdownMenuItem(text={Text("設定")},onClick={expanded=false;m.edit("settings")})
        if(m.lockEnabled) DropdownMenuItem(text={Text("今すぐロック")},onClick={expanded=false;m.background()})
        else DropdownMenuItem(text={Text("画面ロックを設定")},onClick={expanded=false;m.edit("settings",lockSettings=true)})
    }
}

@Composable
fun Sidebar(m:Mobile) {
    var editing by remember {mutableStateOf(-1)}
    var name by remember {mutableStateOf("")}
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha=.3f)).clickable {m.sidebar=false}) {
        Surface(Modifier.fillMaxHeight().fillMaxWidth(.84f).clickable(enabled=false){}) {
            Column(Modifier.safeDrawingPadding().padding(20.dp)) {
                val app=m.home.optJSONObject("appearance") ?: JSONObject()
                val label=if(app.text("app.name_hidden")=="1") "" else app.text("app.name").ifBlank {"Malakt Mahoz"}
                Text((app.text("app.icon")+" "+label).trim(),style=MaterialTheme.typography.titleMedium,maxLines=1)
                Text("ウィンドウ",style=MaterialTheme.typography.titleLarge)
                LazyColumn(Modifier.weight(1f)) {
                    itemsIndexed(m.windows) { i,w ->
                        Row(verticalAlignment=Alignment.CenterVertically) {
                            TextButton(onClick={m.selectWindow(i)},modifier=Modifier.weight(1f)) {
                                val title=w.current.page.ifEmpty {titles[w.current.tab].orEmpty()}
                                Column {
                                    Text((if(i==m.active)"✓ " else "")+w.name.ifEmpty {title},maxLines=2)
                                    val hint=listOf(if(w.name.isEmpty())"" else title,if(i==m.active)m.query else w.query).filter {it.isNotEmpty()}
                                    if(hint.isNotEmpty())Text(hint.joinToString(" · "),style=MaterialTheme.typography.bodySmall,maxLines=1)
                                }
                            }
                            var menu by remember {mutableStateOf(false)}
                            Box {
                                IconButton(onClick={menu=true}) {Icon(Icons.Default.MoreVert,"ウィンドウの操作")}
                                DropdownMenu(expanded=menu,onDismissRequest={menu=false}) {
                                    DropdownMenuItem(text={Text("名前を変更")},onClick={menu=false;editing=i;name=w.name})
                                    DropdownMenuItem(text={Text("複製")},onClick={menu=false;m.selectWindow(i,true)})
                                    DropdownMenuItem(text={Text("上へ移動")},enabled=i>0,onClick={menu=false;editing=-1;m.reorderWindow(i,i-1)})
                                    DropdownMenuItem(text={Text("下へ移動")},enabled=i<m.windows.lastIndex,onClick={menu=false;editing=-1;m.reorderWindow(i,i+1)})
                                    DropdownMenuItem(text={Text("ウィンドウを閉じる")},enabled=m.windows.size>1,onClick={menu=false;editing=-1;m.closeWindow(i)})
                                }
                            }
                        }
                    }
                }
                if(editing in m.windows.indices) {
                    OutlinedTextField(name,{name=it},label={Text("ウィンドウ名")},singleLine=true)
                    Row {
                        TextButton(onClick={editing=-1}) {Text("キャンセル")}
                        Button(onClick={m.windows[editing]=m.windows[editing].copy(name=name.trim());editing=-1;m.saveWindows()}) {Text("保存")}
                    }
                }
                Button(onClick={m.choosingPane=true}) {Text("新しいウィンドウ")}
                TextButton(onClick={m.sidebar=false}) {Text("閉じる")}
            }
        }
    }
}

@Composable
fun PhotoSetting(m:Mobile) {
    val context=LocalContext.current
    val scope=rememberCoroutineScope()
    val key=m.profile
    val picker=rememberLauncherForActivityResult(OpenDocument()){uri->
        if(uri!=null)scope.launch {
            try{
                val file=withContext(Dispatchers.IO){
                    val bounds=BitmapFactory.Options().apply {inJustDecodeBounds=true}
                    context.contentResolver.openInputStream(uri)?.use {BitmapFactory.decodeStream(it,null,bounds)}
                    require(bounds.outWidth>0 && bounds.outHeight>0) {"画像を読み込めません"}
                    val options=BitmapFactory.Options().apply {while(maxOf(bounds.outWidth,bounds.outHeight)/inSampleSize>2048)inSampleSize*=2}
                    val bitmap=context.contentResolver.openInputStream(uri)?.use {BitmapFactory.decodeStream(it,null,options)} ?: error("画像を開けません")
                    val file=java.io.File.createTempFile("wallpaper",".jpg",context.filesDir)
                    file.outputStream().use {require(bitmap.compress(android.graphics.Bitmap.CompressFormat.JPEG,90,it))}
                    file
                }
                if(m.profile==key && !m.locked){
                    val old=m.wallpaper
                    m.setPhoto(file.absolutePath)
                    if(old.isNotEmpty())java.io.File(old).delete()
                }else file.delete()
            }catch(e:Exception){m.error=e.message.orEmpty()}
        }
    }
    Column {
        TextButton(onClick={picker.launch(arrayOf("image/*"))}) {Text("写真から選んで適用")}
        Text("このプロファイルにすぐに適用します。画像を解除するまで同梱の背景より優先します。")
        if(m.wallpaper.isNotEmpty())TextButton(onClick={java.io.File(m.wallpaper).delete();m.setPhoto("")}){Text("画像を解除してテーマの背景に戻す")}
    }
}

@Composable
private fun phase(period:Int,active:Boolean):State<Float>{
    val stopped=android.provider.Settings.Global.getFloat(LocalContext.current.contentResolver,android.provider.Settings.Global.ANIMATOR_DURATION_SCALE,1f)==0f
    if(!active || stopped) return remember { mutableFloatStateOf(0f) }
    val clock=rememberInfiniteTransition(label="motion")
    return clock.animateFloat(0f,1f,infiniteRepeatable(tween(period,easing=LinearEasing)),label="phase")
}

@Composable
fun BotBadge(row:JSONObject,tint:Color,moving:Boolean=false,size:Int=32) {
    val motion=if(moving)row.text("motion") else "still"
    val value=phase(2400,motion.isNotEmpty() && motion!="still")
    Box(Modifier.size(size.dp).graphicsLayer {
        val wave=sin(value.value * 2 * PI).toFloat()
        when(motion) {
            "spin" -> rotationZ=value.value*360
            "pulse" -> { scaleX=1f+abs(wave)*0.16f; scaleY=scaleX }
            "bounce" -> translationY=-5.dp.toPx()*abs(wave)
            "float" -> translationY=3.dp.toPx()*wave
            "sway" -> rotationZ=wave*14f
        }
    }.clip(CircleShape).background(tint.copy(alpha=.14f)),contentAlignment=Alignment.Center) {
        val custom=botImage(row.text("badgeImage"))
        if(custom!=null) Image(custom,null,Modifier.fillMaxSize(),contentScale=ContentScale.Crop)
        else if(row.text("badge").isEmpty()) Icon(Icons.Default.AccountBox,null,Modifier.size((size*.62f).dp),tint=tint) else Text(row.text("badge"))
    }
}

private val styleColors=Regex("(?<=[:,=])#(?:[a-fA-F0-9]{6}|[a-fA-F0-9]{3})(?![a-fA-F0-9])")

@Composable
fun ChatStyleOptions(label:String,bubbles:Boolean,value:String,styles:Map<String,String>,change:(String)->Unit) {
    var custom by remember { mutableStateOf(false) }
    val colors=remember(value){styleColors.findAll(value).toList()}
    val labels=listOf("bot の背景","bot の文字","自分の背景","自分の文字")
    val simple=bubbles && colors.size==4 && value.startsWith("bot:") && value.contains(" me:")
    Column {
        Choice(label,value,if(value in styles)styles else styles+(value to "カスタム"),change)
        colors.forEachIndexed{index,match->
            val token=match.value
            val full=if(token.length==4)"#"+token.drop(1).map{"$it$it"}.joinToString("") else token
            ColorSetting(if(simple)labels[index] else label+"の色 "+(index+1),"",full,""){hex->
                change(value.replaceRange(match.range,hex))
            }
        }
        TextButton(onClick={custom=!custom}){Text(label+"のカスタムスタイル")}
        if(custom)OutlinedTextField(value,change,label={Text("スタイル")},modifier=Modifier.fillMaxWidth())
    }
}

@Composable
fun ChatLayer(layer:JSONObject,modifier:Modifier) {
    val kind=layer.text("kind")
    val colors=layer.strings("colors").map {it.toColor(Color.Transparent)}.ifEmpty {listOf(Color.White)}
    val surface=modifier.alpha(layer.optDouble("alpha",1.0).toFloat())
    if(kind=="image"){
        val bitmap=remember(layer){
            val bytes=android.util.Base64.decode(layer.text("bitmap"),android.util.Base64.DEFAULT)
            val options=BitmapFactory.Options().apply { inJustDecodeBounds=true }
            BitmapFactory.decodeByteArray(bytes,0,bytes.size,options)
            while(max(options.outWidth,options.outHeight)/options.inSampleSize.coerceAtLeast(1)>1600) {
                options.inSampleSize=options.inSampleSize.coerceAtLeast(1)*2
            }
            options.inJustDecodeBounds=false
            BitmapFactory.decodeByteArray(bytes,0,bytes.size,options)?.asImageBitmap()
        }
        val scale=when(layer.text("fit")){
            "contain" -> ContentScale.Fit
            "fill" -> ContentScale.FillBounds
            "none" -> ContentScale.None
            else -> ContentScale.Crop
        }
        if(bitmap!=null) Box(surface) {
            Image(bitmap,null,Modifier.matchParentSize(),contentScale=scale)
            Box(Modifier.matchParentSize().background(Color.Black.copy(alpha=layer.optDouble("veil",0.0).toFloat())))
        }
        return
    }
    val time=phase(8000,kind in setOf("spin","fall","float","sparkle"))
    Canvas(surface) {
        when(kind){
            "fade","tint" -> {
                val a=layer.optDouble("angle",45.0)*PI/180
                val offset=Offset(center.x*cos(a).toFloat(),center.y*sin(a).toFloat())
                if(colors.size==1)drawRect(colors[0])
                else drawRect(Brush.linearGradient(colors,center-offset,center+offset))
            }
            "lines" -> {
                val gap=layer.optDouble("gap",20.0).toFloat().dp.toPx()
                val width=layer.optDouble("width",1.0).toFloat().dp.toPx()
                repeat(min(1024,(size.height/gap).toInt()+1)){ i ->
                    drawLine(colors[i%colors.size],Offset(0f,i*gap),Offset(size.width,i*gap),width)
                }
            }
            else -> repeat(layer.optInt("count",24)){i->
                val part=(time.value*layer.optDouble("speed",1.0)+i*0.618)%1.0
                val angle=part*2*PI
                val seed=layer.optInt("seed",0)
                var x=((i*31+4+seed)%97)/97f
                var y=((i*53+7+seed)%97)/97f
                when(kind) {
                    "float" -> y=1f-part.toFloat()
                    "fall" -> y=part.toFloat()
                    "spin" -> { x+=cos(angle).toFloat()*0.06f; y+=sin(angle).toFloat()*0.04f }
                }
                val low=layer.optDouble("min",6.0)
                val diameter=low+(layer.optDouble("max",16.0)-low)*(i%7)/6
                val ratio=if(kind=="sparkle") .35+.65*abs(sin(angle*2)) else 1.0
                val radius=(diameter*ratio/2).toFloat().dp.toPx()
                val color=colors[i%colors.size]
                val at=Offset(x*size.width,y*size.height)
                val count=when(layer.text("shape")){"star"->10;"rays"->16;else->0}
                if(count==0)drawCircle(color,radius,at)
                else drawPath(Path().apply {
                    repeat(count){j->
                        val r=radius*(if(j%2==0)1f else if(count==10).43f else .23f)
                        val a=j*2*PI/count-PI/2+(if(kind=="spin")angle else 0.0)
                        val px=at.x+r*cos(a).toFloat()
                        val py=at.y+r*sin(a).toFloat()
                        if(j==0)moveTo(px,py) else lineTo(px,py)
                    }
                    close()
                },color)
            }
        }
    }
}

private const val iconData="data:image/png;base64,"

fun customBotIcon(icon:String)=icon.startsWith(iconData) || icon.startsWith("custom-")

@Composable
private fun botImage(value:String):ImageBitmap?=remember(value) {
    if(value.isEmpty() || value.length>512*1024)null
    else runCatching {
        val bytes=android.util.Base64.decode(value,android.util.Base64.DEFAULT)
        val bounds=BitmapFactory.Options().apply { inJustDecodeBounds=true }
        BitmapFactory.decodeByteArray(bytes,0,bytes.size,bounds)
        if(bounds.outWidth in 1..256 && bounds.outHeight in 1..256)BitmapFactory.decodeByteArray(bytes,0,bytes.size)?.asImageBitmap() else null
    }.getOrNull()
}

@Composable
fun BotImagePicker(m:Mobile,id:String,icon:String,change:(String)->Unit) {
    val context=LocalContext.current
    val scope=rememberCoroutineScope()
    val key=m.profile
    val picker=rememberLauncherForActivityResult(OpenDocument()){uri->
        if(uri!=null)scope.launch {
            try {
                val value=withContext(Dispatchers.IO){
                    val bounds=BitmapFactory.Options().apply { inJustDecodeBounds=true }
                    context.contentResolver.openInputStream(uri)?.use {BitmapFactory.decodeStream(it,null,bounds)}
                    require(bounds.outWidth>0 && bounds.outHeight>0) {"画像を読み込めません"}
                    val options=BitmapFactory.Options().apply {while(maxOf(bounds.outWidth,bounds.outHeight)/inSampleSize>160)inSampleSize*=2}
                    val bitmap=context.contentResolver.openInputStream(uri)?.use {BitmapFactory.decodeStream(it,null,options)} ?: error("画像を開けません")
                    val out=java.io.ByteArrayOutputStream()
                    require(bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG,100,out) && out.size()<=256*1024){"アイコンの画像を選び直してください"}
                    iconData+android.util.Base64.encodeToString(out.toByteArray(),android.util.Base64.NO_WRAP)
                }
                if(m.profile==key && !m.locked)change(value)
            }catch(e:Exception){if(m.profile==key && !m.locked)m.error=e.message.orEmpty()}
        }
    }
    Row(verticalAlignment=Alignment.CenterVertically) {
        if(customBotIcon(icon)){
            val data=if(icon.startsWith(iconData))icon.removePrefix(iconData) else m.home.rows("bots").firstOrNull {it.text("id")==id}?.text("badgeImage").orEmpty()
            botImage(data)?.let {Image(it,null,Modifier.size(44.dp).clip(CircleShape),contentScale=ContentScale.Crop)}
            TextButton(onClick={change("")}) {Text("画像を解除")}
        }
        TextButton(onClick={picker.launch(arrayOf("image/*"))}) {Text("アイコン画像を選択")}
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PaneChooser(m:Mobile){
    var query by remember { mutableStateOf("") }
    var selected by remember { mutableStateOf("") }
    val options=m.home.rows("panes").filter {(it.text("name")+" "+it.text("hint")).contains(query,true)}
    val current=options.firstOrNull{it.text("id")==selected} ?: options.firstOrNull()
    ModalBottomSheet(onDismissRequest={m.choosingPane=false},sheetState=rememberModalBottomSheetState(skipPartiallyExpanded=true)){
        Column(Modifier.fillMaxWidth().fillMaxHeight(.9f).imePadding().padding(horizontal=16.dp),verticalArrangement=Arrangement.spacedBy(12.dp)){
            Text("新しいウィンドウ",style=MaterialTheme.typography.titleLarge)
            LazyColumn(Modifier.weight(1f),verticalArrangement=Arrangement.spacedBy(10.dp)){
                item {
                    Surface(shape=RoundedCornerShape(22.dp),tonalElevation=4.dp){
                        Column(Modifier.fillMaxWidth().heightIn(min=164.dp).padding(16.dp),horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.Center) {
                            if(current==null) Text("一致する候補がありません") else {
                                val actor=m.home.rows("bots").firstOrNull {it.text("id")==current.text("bot")}
                                if(actor!=null)BotBadge(actor,MaterialTheme.colorScheme.primary,size=56)
                                else Icon(when(current.text("id")){
                                    "home" -> Icons.Default.Home
                                    "chats" -> Icons.Default.Email
                                    "timer","focus" -> Icons.Default.Refresh
                                    "notices" -> Icons.Default.Notifications
                                    "console" -> Icons.Default.KeyboardArrowRight
                                    else -> Icons.Default.CheckCircle
                                },null,Modifier.size(48.dp))
                                Text(current.text("name"),style=MaterialTheme.typography.titleMedium)
                                Text(current.text("hint"),style=MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
                items(options.chunked(2)) { pair ->
                    Row(horizontalArrangement=Arrangement.spacedBy(8.dp)){
                        pair.forEach{entry->
                            FilterChip(selected=current===entry,onClick={selected=entry.text("id")},label={Text(entry.text("name"))},modifier=Modifier.weight(1f))
                        }
                    }
                }
            }
            Row(verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(query,{query=it},singleLine=true,label={Text("ペインの名前")},modifier=Modifier.weight(1f))
                Button(onClick={m.choosingPane=false;m.selectWindow(pane=current)},enabled=current!=null && !m.busy){Text("開く")}
            }
            TextButton(onClick={m.choosingPane=false}){Text("キャンセル")}
        }
    }
}
