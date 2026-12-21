package app.malakt.mobile

import android.graphics.Typeface
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import java.io.File
import kotlinx.coroutines.*

private val systemFonts by lazy {
    File("/system/fonts").listFiles().orEmpty().filter {
        it.isFile && it.canRead() && it.extension in setOf("ttf","otf","ttc")
    }.associateBy {it.nameWithoutExtension}
}

fun namedFont(name:String):FontFamily {
    val face=systemFonts[name]?.let {runCatching { Typeface.createFromFile(it) }.getOrNull()}
    return FontFamily(face ?: Typeface.create(name,0))
}

@Composable
fun FontSelection(label:String,mono:Boolean,selected:String,choose:(String)->Unit){
    var open by remember {mutableStateOf(false)}
    OutlinedButton(onClick={open=true},modifier=Modifier.fillMaxWidth()){
        Text(label,Modifier.weight(1f))
        Text(selected.ifEmpty {"標準"},Modifier.weight(1f),maxLines=2)
    }
    if(open) {
        var query by remember {mutableStateOf("")}
        var families by remember(mono){mutableStateOf(emptyList<String>())}
        LaunchedEffect(mono){
            families=withContext(Dispatchers.Default){
                val paint=android.graphics.Paint().apply {textSize=32f}
                systemFonts.filter { (_,file) ->
                    runCatching {
                        paint.typeface=Typeface.createFromFile(file)
                        paint.hasGlyph("a") && (!mono || (paint.measureText("i")==paint.measureText("W") && paint.measureText("W")==paint.measureText("0")))
                    }.getOrDefault(false)
                }.keys.sorted()
            }
        }
        AlertDialog(onDismissRequest={open=false},title={Text(label)},text={
            Column {
                OutlinedTextField(query,{query=it},label={Text("フォントを検索")},singleLine=true)
                LazyColumn(Modifier.heightIn(max=380.dp)){
                    items(families.filter {it.contains(query,true)},key={it}){name->
                        Column(Modifier.fillMaxWidth().clickable{choose(name);open=false}.padding(vertical=8.dp)) {
                            Text((if(name==selected)"✓ " else "")+name,style=MaterialTheme.typography.labelSmall)
                            Text("あいうえお  AaBb  012345",fontFamily=remember(name){namedFont(name)})
                        }
                    }
                }
            }
        },confirmButton={TextButton(onClick={open=false}){Text("閉じる")}},
            dismissButton={TextButton(onClick={choose("");open=false}){Text("標準")}})
    }
}

@Composable
fun NumberSetting(title:String,value:String,limits:IntRange,unit:String,change:(String)->Unit){
    val n=value.toIntOrNull() ?: limits.first
    val invalid=value.isNotEmpty() && value.toIntOrNull() !in limits
    Row(verticalAlignment=Alignment.CenterVertically) {
        TextButton(onClick={change((n-1).coerceIn(limits).toString())}){Text("−")}
        OutlinedTextField(value,{v->if(v.length<=limits.last.toString().length && v.all {it in '0'..'9'})change(v)},
            label={Text(title)},suffix={Text(unit)},singleLine=true,modifier=Modifier.weight(1f).testTag("numeric-input"),isError=invalid,
            keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Number))
        TextButton(onClick={change((n+1).coerceIn(limits).toString())}){Text("＋")}
    }
    if(invalid)Text("${limits.first}〜${limits.last}の範囲で入力してください",color=MaterialTheme.colorScheme.error)
}

@Composable
fun ColorSetting(label:String,id:String,value:String,scene:String,change:(String)->Unit){
    var open by remember{mutableStateOf(false)}
    val base=standardColors(if(id=="Accent")MaterialTheme.colorScheme.background.luminance()<.5f else id=="Dark")
    val color=value.toColor(scene.toColor(if(id=="Accent")base.primary else base.background))
    Row(verticalAlignment=Alignment.CenterVertically) {
        OutlinedButton(onClick={open=true},modifier=Modifier.weight(1f)){
            Text(label,Modifier.weight(1f))
            Box(Modifier.size(28.dp).background(color,CircleShape).border(1.dp,MaterialTheme.colorScheme.outline,CircleShape))
        }
        if(id.isNotEmpty())TextButton(onClick={change("")},enabled=value.isNotEmpty()){Text("標準")}
    }
    if(open) {
        val initial=remember { FloatArray(3).also {android.graphics.Color.RGBToHSV((color.red*255).toInt(),(color.green*255).toInt(),(color.blue*255).toInt(),it)} }
        var h by remember{mutableFloatStateOf(initial[0])}
        var s by remember{mutableFloatStateOf(initial[1])}
        var v by remember{mutableFloatStateOf(initial[2])}
        val rgb=android.graphics.Color.HSVToColor(floatArrayOf(h,s,v))
        AlertDialog(onDismissRequest={open=false},title={Text(label)},text={
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Box(Modifier.fillMaxWidth().height(62.dp).background(Color(rgb),MaterialTheme.shapes.medium))
                Text("色相");Slider(h,{h=it},valueRange=0f..360f)
                Text("彩度");Slider(s,{s=it})
                Text("明るさ");Slider(v,{v=it},modifier=Modifier.testTag("brightness"))
            }
        },confirmButton={Button(onClick={change("#%06X".format(rgb and 0xffffff));open=false}){Text("選択")}},
            dismissButton={TextButton(onClick={open=false}){Text("キャンセル")}})
    }
}

fun appIcons(value:String)=listOf(value,"","⭐","🎨","✨","🌿","📌","📋","🕊️","🌙","🪐","🌸","🍀","💡","📚","💻","🚀","🎯","🐈","🤖","☕️").associateWith{it.ifEmpty{"標準"}}

@Composable
fun OptionalModel(label:String,value:String,models:List<org.json.JSONObject>,select:(String)->Unit) {
    val standard=org.json.JSONObject().put("id","").put("name","選択中のモデルを使う").put("group","標準")
    ModelPicker(value,listOf(standard)+models,titleLabel=label,select=select)
}

@Composable
fun DailyTimeSetting(label:String,value:String,change:(String)->Unit) {
    val context=LocalContext.current
    Row(verticalAlignment=Alignment.CenterVertically) {
        Text(label,Modifier.weight(1f))
        if(value.isNotEmpty())TextButton(onClick={
            val parts=value.split(":")
            android.app.TimePickerDialog(context,{_,hour,minute->
                change("%02d:%02d".format(java.util.Locale.ROOT,hour,minute))
            },parts.first().toIntOrNull() ?: 9,parts.last().toIntOrNull() ?: 0,android.text.format.DateFormat.is24HourFormat(context)).show()
        }){Text(value)}
        Switch(value.isNotEmpty(),{change(if(it)"09:00" else "")})
    }
}
