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
    val effects=look.strings("effects")
    val time=phase(8000,effects.isNotEmpty())
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(brush).drawBehind {
        if(effects.isNotEmpty()) repeat(24){i->
            val effect=effects[i%effects.size]
            val part=(time.value+i*0.618f)%1f
            val angle=part*2*PI
            var x=((i*31+4)%97)/97f
            var y=((i*53+7)%97)/97f
            when(effect) {
                "float" -> y=1f-part
                "fall" -> y=part
                "spin" -> { x+=cos(angle).toFloat()*0.06f; y+=sin(angle).toFloat()*0.04f }
            }
            val radius=if(effect=="sparkle") 2f+3*abs(sin(angle*2)).toFloat() else (3+i%6).toFloat()
            drawCircle(Color.White.copy(alpha=0.4f),radius.dp.toPx(),Offset(x*size.width,y*size.height))
        }
    }.padding(12.dp),verticalArrangement=Arrangement.spacedBy(8.dp)) {
        source.rows("history").forEach {row ->
            val me=row.text("k")=="user"
            val style=look.optJSONObject((if(me)"me" else "bot")+(if(dark)"Dark" else "Light")) ?: JSONObject()
            val fill=style.color("fill",if(me) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface)
            Surface(Modifier.align(if(me)Alignment.End else Alignment.Start),shape=RoundedCornerShape(16.dp),
                border=if(style.text("border").isNotEmpty())BorderStroke(1.dp,style.color("border",Color.Transparent)) else null,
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

@Composable
private fun phase(period:Int,active:Boolean):State<Float>{
    val stopped=android.provider.Settings.Global.getFloat(LocalContext.current.contentResolver,android.provider.Settings.Global.ANIMATOR_DURATION_SCALE,1f)==0f
    if(!active || stopped) return remember { mutableFloatStateOf(0f) }
    val clock=rememberInfiniteTransition(label="motion")
    return clock.animateFloat(0f,1f,infiniteRepeatable(tween(period,easing=LinearEasing)),label="phase")
}

@Composable
fun BotBadge(row:JSONObject,tint:Color) {
    val motion=row.text("motion")
    val value=phase(2400,motion.isNotEmpty() && motion!="still")
    Box(Modifier.padding(10.dp).size(24.dp).graphicsLayer {
        val wave=sin(value.value * 2 * PI).toFloat()
        when(motion) {
            "spin" -> rotationZ=value.value*360
            "pulse" -> { scaleX=1f+abs(wave)*0.16f; scaleY=scaleX }
            "bounce" -> translationY=-5.dp.toPx()*abs(wave)
            "float" -> translationY=3.dp.toPx()*wave
            "sway" -> rotationZ=wave*14f
        }
    },contentAlignment=Alignment.Center) {
        if(row.text("badge").isEmpty()) Icon(Icons.Default.AccountBox,null,tint=tint) else Text(row.text("badge"))
    }
}

@Composable
fun ChatStyleOptions(values:MutableMap<String,String>,id:String) {
    var expanded by remember { mutableStateOf(false) }
    val styles=if(id=="background") mapOf(
        "標準" to "", "青い空" to "fade:#ddecff,#e7faf8","夕暮れ" to "fade:#fbe4ee,#ffdeba","夜" to "fade:#182134,#31234a",
        "星空" to "fade:#182134,#31234a sparkle","泡" to "fade:#20718a,#2c4477 float",
        "回転" to "fade:#8e4ec6,#3e63dd spin","雪" to "fade:#475c87,#a4bce2 fall"
    ) else mapOf("標準" to "","青い空" to "bot:#e2ecff,#152143 me:#235bb0,#ffffff","夕暮れ" to "bot:#fce5eb,#422433 me:#9a345b,#ffffff","夜" to "bot:#303653,#ffffff me:#6a4ab9,#ffffff")
    Box {
        TextButton(onClick={expanded=true}) { Text("スタイルを選ぶ") }
        DropdownMenu(expanded=expanded,onDismissRequest={expanded=false}) {
            styles.forEach { (label,style) -> DropdownMenuItem(text={Text(label)},onClick={values[id]=style;expanded=false}) }
        }
    }
}
