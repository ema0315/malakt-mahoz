package app.malakt.mobile

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.*
import androidx.compose.ui.unit.*
import kotlinx.coroutines.delay
import kotlin.math.*

private val dotMasks=listOf(listOf(14, 17, 19, 21, 25, 17, 14), listOf(4, 12, 4, 4, 4, 4, 14), listOf(14, 17, 1, 2, 4, 8, 31), listOf(30, 1, 1, 14, 1, 1, 30), listOf(2, 6, 10, 18, 31, 2, 2), listOf(31, 16, 30, 1, 1, 17, 14), listOf(6, 8, 16, 30, 17, 17, 14), listOf(31, 1, 2, 4, 8, 8, 8), listOf(14, 17, 17, 14, 17, 17, 14), listOf(14, 17, 17, 15, 1, 2, 12))
private val segmentMasks=listOf(126,48,109,121,51,91,95,112,127,123)

@Composable
private fun Digits(value:String,dots:Boolean){
    val color=MaterialTheme.colorScheme.onSurface
    Canvas(Modifier.width(210.dp).height(52.dp)){
        val u=min(size.width/(value.length*6),size.height/8)
        val start=(size.width-u*value.length*6)/2
        value.forEachIndexed{i,ch->
            val digit=ch.digitToIntOrNull()
            val x=start+i*u*6
            if(digit==null) {
                drawCircle(color,u*.45f,Offset(x+2*u,5.5f*u))
                if(ch==':')drawCircle(color,u*.45f,Offset(x+2*u,2.5f*u))
            }else if(dots){
                for(y in 0..6)for(j in 0..4)if(dotMasks[digit][y] and (16 shr j)!=0)
                    drawCircle(color,u*.39f,Offset(x+(j+.5f)*u,(y+.6f)*u))
            }else{
                val points=listOf(1f to .5f,4.3f to 1f,4.3f to 4.2f,1f to 7f,.7f to 4.2f,.7f to 1f,1f to 3.75f)
                points.forEachIndexed{j,(a,b)->
                    if(segmentMasks[digit] and (64 shr j)!=0){
                        val p=Offset(x+a*u,b*u)
                        drawLine(color,p,p+if(j==0 || j==3 || j==6)Offset(3*u,0f) else Offset(0f,2.4f*u),u*.65f,StrokeCap.Round)
                    }
                }
            }
        }
    }
}

@Composable
fun Clocks(m: Mobile,focus:Boolean) {
    val state=m.clock
    val context=LocalContext.current
    val key=if(focus)"focusFace" else "face"
    val face=state.text(key)
    val active=state.optBoolean(if(focus)"active" else "running")
    val run=state.text(if(focus)"focusRun" else "run")
    val countdown=state.text("mode")!="stopwatch"
    val editable=!focus && countdown && !active
    val time=state.text(if(focus)"focus" else "timer")
    val progress=state.optDouble(if(focus)"focusProgress" else "progress",0.0).toFloat()
    val seconds=state.optLong(if(focus)"focusSeconds" else "seconds")
    val color=if(face=="tomato")Color.Red else if(run=="done") Color(0xff37ac71) else MaterialTheme.colorScheme.primary
    val secondary=MaterialTheme.colorScheme.onSurface.copy(alpha=.13f)
    var choosing by remember {mutableStateOf(false)}
    var duration by remember{mutableStateOf(-1)}
    LaunchedEffect(Unit) {
        while(true) {
            if(m.form==null && m.error.isEmpty() && !m.busy && !m.sidebar && !m.choosingPane) m.tick()
            delay(1000)
        }
    }
    Column(Modifier.fillMaxWidth(),verticalArrangement=Arrangement.spacedBy(12.dp),horizontalAlignment=Alignment.CenterHorizontally){
        Row(verticalAlignment=Alignment.CenterVertically){
            Text(state.rows(key+"s").firstOrNull{it.text("id")==face}?.text("name").orEmpty(),Modifier.weight(1f),maxLines=1)
            if(!focus){
                TextButton(onClick={m.tick("countdown")},contentPadding=PaddingValues(2.dp)){Text("カウントダウン",fontWeight=if(countdown)FontWeight.Bold else FontWeight.Normal,fontSize=12.sp)}
                TextButton(onClick={m.tick("stopwatch")},contentPadding=PaddingValues(2.dp)){Text("ストップウォッチ",fontWeight=if(countdown)FontWeight.Normal else FontWeight.Bold,fontSize=12.sp)}
            }
            Box{
                IconButton(onClick={choosing=true}){Icon(Icons.Default.MoreVert,"表示テーマ")}
                DropdownMenu(expanded=choosing,onDismissRequest={choosing=false}){
                    state.rows(key+"s").forEach{row->
                        DropdownMenuItem(text={Text((if(row.text("id")==face)"✓ " else "")+row.text("name"))},onClick={choosing=false;m.tick(key,row.text("id"))})
                    }
                }
            }
            if(focus)IconButton(onClick={m.edit("focus")}){Icon(Icons.Default.Settings,"作業と休憩の設定")}
        }
        val analog=face=="analog" || face=="roman"
        Box(Modifier.padding(vertical=20.dp).size(236.dp).clickable(enabled=editable){duration=state.optInt("length",300)},contentAlignment=Alignment.Center){
            Canvas(Modifier.fillMaxSize().padding(5.dp)){
                if(analog || face in setOf("ring","jacket","tomato")){
                    drawCircle(secondary,style=Stroke(width=8.dp.toPx()))
                    drawArc(color,-90f,progress*360,false,style=Stroke(width=8.dp.toPx(),cap=StrokeCap.Round))
                }
                if(face=="jacket")for(i in 1..9)drawCircle(color.copy(alpha=.16f),radius=size.width*i/20,style=Stroke(width=2.dp.toPx()))
                if(analog){
                    fun hand(angle:Double,length:Float,thick:Float){
                        drawLine(color,center,center+Offset(sin(angle).toFloat(),-cos(angle).toFloat())*(size.width*length),thick.dp.toPx(),StrokeCap.Round)
                    }
                    hand(PI*seconds/30,.37f,3f)
                    hand(PI*seconds/1800,.24f,4f)
                }
            }
            if(analog)for(n in 0..11){
                val roman=listOf("XII","I","II","III","IV","V","VI","VII","VIII","IX","X","XI")
                Text(if(face=="roman")roman[n] else (if(n==0)12 else n).toString(),Modifier.offset((sin(n*PI/6)*98).dp,(-cos(n*PI/6)*98).dp),style=MaterialTheme.typography.labelSmall)
            }
            Column(Modifier.background(if(analog)MaterialTheme.colorScheme.surface.copy(alpha=.9f) else Color.Transparent,RoundedCornerShape(12.dp)),horizontalAlignment=Alignment.CenterHorizontally){
                if(face=="hourglass" || face=="tomato")Text(if(face=="tomato")"🍅" else "⏳",fontSize=32.sp)
                Text(state.text(if(focus)"phase" else "status"),style=MaterialTheme.typography.bodyMedium)
                when(face){
                    "kanji"-> Row{state.strings(if(focus)"focusKanji" else "kanji").reversed().forEach{Text(it.toList().joinToString("\n"),fontSize=20.sp)}}
                    "dots","segments" -> Digits(time,face=="dots")
                    "flip" -> Row(horizontalArrangement=Arrangement.spacedBy(3.dp)){time.forEach{c->Text(c.toString(),Modifier.background(if(c.isDigit())secondary else Color.Transparent,RoundedCornerShape(4.dp)).padding(2.dp),fontSize=if(time.length>6)20.sp else 32.sp,fontFamily=FontFamily.Monospace)}}
                    else -> Text(time,fontFamily=FontFamily.Monospace,fontSize=when{time.length>7->23.sp;analog->30.sp;face=="minimal"->50.sp;else->42.sp},color=MaterialTheme.colorScheme.onSurface.copy(alpha=if(run=="paused").6f else 1f))
                }
                if(focus)Row(horizontalArrangement=Arrangement.spacedBy(4.dp)){
                    repeat(state.optInt("rounds",4).coerceIn(0,20)){n->Box(Modifier.size(7.dp).background(if(n<state.optInt("done"))color else Color.Transparent,CircleShape).border(1.dp,secondary,CircleShape))}
                }
            }
        }
        if(focus)Choice("作業",state.text("task"),mapOf("" to "タスクなし")+m.home.rows("tasks").associate{it.text("id") to it.text("title")}){m.tick("select",it)}
        else Row(Modifier.height(44.dp).horizontalScroll(rememberScrollState()),horizontalArrangement=Arrangement.spacedBy(5.dp)){
            if(editable)listOf(1,3,5,10,30).forEach{min->
                FilterChip(selected=run=="ready" && state.optInt("length")==min*60,onClick={m.tick("length",length=min*60)},label={Text("$min 分")})
            }
        }
        Row(horizontalArrangement=Arrangement.spacedBy(18.dp),verticalAlignment=Alignment.CenterVertically){
            IconButton(onClick={m.tick(if(focus)"stop" else "reset")},enabled=run!="ready"){
                if(focus)Text("□",fontSize=22.sp) else Icon(Icons.Default.Refresh,"リセット")
            }
            OutlinedIconButton(onClick={m.tick(if(focus){if(active)"pause" else "work"}else if(active)"hold" else "start")}){
                if(active)Text("Ⅱ",fontSize=22.sp)else Icon(Icons.Default.PlayArrow,"開始")
            }
            if(focus)TextButton(onClick={m.tick("skip")}){ Text("スキップ") }
            else if(countdown)IconButton(onClick={m.tick("add")}){Icon(Icons.Default.Add,"1 分追加")}
            else Spacer(Modifier.size(48.dp))
        }
        if(focus) Row{
            listOf("前の曲" to 88,"再生・一時停止" to 85,"次の曲" to 87).forEach{(name,code)->
                TextButton(onClick={
                    val audio=context.getSystemService(android.media.AudioManager::class.java)
                    for(action in 0..1)audio.dispatchMediaKeyEvent(android.view.KeyEvent(action,code))
                }){Text(name)}
            }
        }
    }
    if(duration>=0)AlertDialog(onDismissRequest={duration=-1},title={Text("時間を変える")},text={
        Column {
            listOf("時間" to 3600,"分" to 60,"秒" to 1).forEach{(title,scale)->
                val max=if(scale==3600)99 else 59
                val n=duration/scale%(max+1)
                NumberSetting(title,n.toString(),0..max,""){value->
                    val num=if(value.isBlank())0 else value.toInt()
                    if(num<=max)duration+=(num-n)*scale
                }
            }
        }
    },confirmButton={Button(onClick={m.tick("length",length=duration);duration=-1},enabled=duration>0){Text("時間を設定")}},
        dismissButton={TextButton(onClick={duration=-1}){Text("キャンセル")}})
}
