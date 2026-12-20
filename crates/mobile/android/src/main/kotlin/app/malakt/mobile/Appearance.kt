package app.malakt.mobile

import android.graphics.BitmapFactory
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import kotlinx.coroutines.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.RoundedCornerShape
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
}

@Composable
fun Transcript(source:JSONObject) {
    val look=source.optJSONObject("look") ?: JSONObject()
    val colors=look.strings("colors").map {it.toColor(Color.Transparent)}
    val dark=MaterialTheme.colorScheme.background.luminance()<.5f
    val brush=Brush.linearGradient(if(colors.size>1) colors else List(2){colors.firstOrNull() ?: Color.Transparent})
    Column(Modifier.fillMaxWidth().background(brush,RoundedCornerShape(16.dp)).padding(12.dp),verticalArrangement=Arrangement.spacedBy(8.dp)) {
        source.rows("history").forEach {row ->
            val me=row.text("k")=="user"
            val style=look.optJSONObject((if(me)"me" else "bot")+(if(dark)"Dark" else "Light")) ?: JSONObject()
            val fill=style.color("fill",if(me) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface)
            Surface(Modifier.align(if(me)Alignment.End else Alignment.Start),shape=RoundedCornerShape(16.dp),
                color=fill.copy(alpha=style.optDouble("alpha",1.0).toFloat().coerceIn(0f,1f)),contentColor=style.color("text",MaterialTheme.colorScheme.onSurface)) {
                SelectionContainer {Text(row.text("t"),Modifier.padding(12.dp))}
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
                                Text((if(i==m.active)"✓ " else "")+w.current.page.ifEmpty {titles[w.current.tab].orEmpty()})
                            }
                            IconButton(onClick={m.closeWindow(i)},enabled=m.windows.size>1) {Icon(Icons.Default.Close,"閉じる")}
                        }
                    }
                }
                Button(onClick={m.selectWindow()}) {Text("新しいウィンドウ")}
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
