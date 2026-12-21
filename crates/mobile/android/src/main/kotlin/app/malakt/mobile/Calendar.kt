package app.malakt.mobile

import android.Manifest.permission.*
import android.content.ContentProviderOperation
import android.content.ContentResolver
import android.content.ContentValues
import android.provider.CalendarContract.*
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import java.time.*
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.*
import org.json.JSONObject

private val stamp=DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm")
private fun date(raw:String):Long {
    if(raw.length==10) return LocalDate.parse(raw).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
    return LocalDateTime.parse(raw.replace('T',' '),stamp).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
}

private fun calendars(resolver:ContentResolver,write:Boolean):Map<String,String> {
    val rows=linkedMapOf<String,String>()
    resolver.query(Calendars.CONTENT_URI,arrayOf(Calendars._ID,Calendars.CALENDAR_DISPLAY_NAME),
        "visible=1 AND calendar_access_level>=?",arrayOf((if(write)Calendars.CAL_ACCESS_CONTRIBUTOR else Calendars.CAL_ACCESS_READ).toString()),null)?.use { c ->
        while(c.moveToNext()) rows[c.getString(0)]=c.getString(1).orEmpty()
    }
    return rows
}

private fun occurrences(resolver:ContentResolver,calendar:String,days:Int,alerts:Boolean,key:String?):List<JSONObject>{
    val day=LocalDate.now()
    val utc=day.atStartOfDay(ZoneOffset.UTC)
    val local=day.atStartOfDay(ZoneId.systemDefault())
    val anchor=key?.substringAfterLast('.')?.toLongOrNull()
    val begin=anchor?.minus(60000) ?: minOf(utc.toInstant(),local.toInstant()).toEpochMilli()
    val end=anchor?.plus(60000) ?: maxOf(utc.plusDays(days.toLong()).toInstant(),local.plusDays(days.toLong()).toInstant()).toEpochMilli()
    val uri=Instances.CONTENT_URI.buildUpon().appendPath(begin.toString()).appendPath(end.toString()).build()
    val rows=mutableListOf<JSONObject>()
    resolver.query(uri,arrayOf(Instances.EVENT_ID,Instances.TITLE,Instances.DESCRIPTION,Instances.BEGIN,Instances.ALL_DAY,Instances.END,Instances.HAS_ALARM,
        Instances.RRULE,Instances.RDATE,Instances.ORIGINAL_ID,Instances.STATUS),"calendar_id=?",arrayOf(calendar),"begin ASC")?.use {c->
        while(c.moveToNext()){
            if((alerts && c.getInt(6)==0) || c.getInt(10)==Events.STATUS_CANCELED || (c.isNull(7) && c.isNull(8) && c.isNull(9)))continue
            val start=c.getLong(3)
            val id="occurrence."+c.getString(0)+"."+start
            if(key!=null && key!=id)continue
            val allDay=c.getInt(4)==1
            val time=Instant.ofEpochMilli(start).atZone(if(allDay)ZoneOffset.UTC else ZoneId.systemDefault())
            if(key==null && (time.toLocalDate()<day || time.toLocalDate()>=day.plusDays(days.toLong())))continue
            val due=if(allDay)time.toLocalDate().toString() else time.format(stamp)
            rows+=JSONObject().put("id",id).put("title",c.getString(1).orEmpty()).put("description",c.getString(2).orEmpty())
                .put("due",due).put("start",start).put("alarm",c.getInt(6)!=0).put("duration",c.getLong(5)-start)
        }
    }
    return rows.distinctBy {it.text("id")}
}

internal fun events(resolver:ContentResolver,calendar:String,id:String?=null,days:Int=90,alerts:Boolean=false,recurring:Boolean=false):List<JSONObject> {
    if(id?.startsWith("occurrence.")==true)return if(recurring)occurrences(resolver,calendar,days,alerts,id) else emptyList()
    val start=LocalDate.now().atStartOfDay(ZoneId.systemDefault())
    val filter=if(id==null) "((allDay=0 AND dtstart>=? AND dtstart<?) OR (allDay=1 AND dtstart>=? AND dtstart<?))" else "_id=?"
    val day=start.toLocalDate().atStartOfDay(ZoneOffset.UTC)
    val args=if(id==null) arrayOf(calendar,start.toInstant().toEpochMilli().toString(),start.plusDays(days.toLong()).toInstant().toEpochMilli().toString(),day.toInstant().toEpochMilli().toString(),day.plusDays(days.toLong()).toInstant().toEpochMilli().toString()) else arrayOf(calendar,id)
    val rows=mutableListOf<JSONObject>()
    resolver.query(Events.CONTENT_URI,arrayOf(Events._ID,Events.TITLE,Events.DESCRIPTION,Events.DTSTART,Events.ALL_DAY,Events.DTEND,Events.HAS_ALARM),
        "calendar_id=? AND deleted=0 AND rrule IS NULL AND rdate IS NULL AND original_id IS NULL AND $filter",args,"dtstart ASC")?.use { c ->
        while(c.moveToNext()) {
            if(alerts && c.getInt(6)==0)continue
            val instant=Instant.ofEpochMilli(c.getLong(3))
            val due=if(c.getInt(4)==1) instant.atZone(ZoneOffset.UTC).toLocalDate().toString() else instant.atZone(ZoneId.systemDefault()).format(stamp)
            rows+=JSONObject().put("id",c.getString(0)).put("title",c.getString(1).orEmpty()).put("description",c.getString(2).orEmpty())
                .put("due",due).put("start",c.getLong(3)).put("alarm",c.getInt(6)!=0).put("duration",c.getLong(5)-c.getLong(3))
        }
    }
    if(id==null && recurring)rows.addAll(occurrences(resolver,calendar,days,alerts,null))
    return rows.sortedBy {it.optLong("start")}
}

internal fun writeEvent(resolver:ContentResolver,calendar:String,task:JSONObject,old:JSONObject?,remind:Boolean):String {
    val day=task.text("due").length==10
    val start=date(task.text("due"))
    val duration=old?.optLong("duration")?.takeIf { it>0 && day==(old.text("due").length==10) } ?: if(day)86400000L else 3600000L
    val fields=ContentValues().apply {
        put(Events.CALENDAR_ID,calendar.toLong())
        if(remind)put(Events.HAS_ALARM,1)
        put(Events.TITLE,task.text("title"))
        put(Events.DESCRIPTION,task.text("description"))
        put(Events.DTSTART,start)
        put(Events.DTEND,start+duration)
        put(Events.ALL_DAY,if(day)1 else 0)
        put(Events.EVENT_TIMEZONE,if(day)"UTC" else ZoneId.systemDefault().id)
    }
    val ops=arrayListOf<ContentProviderOperation>()
    val id=old?.text("id")
    if(id!=null) {
        ops+=ContentProviderOperation.newUpdate(Events.CONTENT_URI)
            .withSelection("_id=? AND calendar_id=? AND deleted=0 AND dtstart=? AND (title=? OR (title IS NULL AND ?='')) AND (description=? OR (description IS NULL AND ?='')) AND rrule IS NULL AND rdate IS NULL AND original_id IS NULL",
                arrayOf(id,calendar,old.text("start"),old.text("title"),old.text("title"),old.text("description"),old.text("description")))
            .withValues(fields).withExpectedCount(1).build()
    } else ops+=ContentProviderOperation.newInsert(Events.CONTENT_URI).withValues(fields).build()
    if(remind && old?.optBoolean("alarm")!=true){
        val alarm=ContentProviderOperation.newInsert(Reminders.CONTENT_URI)
            .withValue(Reminders.MINUTES,0).withValue(Reminders.METHOD,Reminders.METHOD_ALERT)
        if(id==null) alarm.withValueBackReference(Reminders.EVENT_ID,0)
        else alarm.withValue(Reminders.EVENT_ID,id.toLong())
        ops+=alarm.build()
    }
    val result=resolver.applyBatch(android.provider.CalendarContract.AUTHORITY,ops)
    return id ?: result.first().uri?.lastPathSegment ?: error("予定を保存できませんでした")
}

data class CalendarChange(val source:JSONObject,val before:JSONObject?,val missing:Boolean,val addAlert:Boolean) {
    val id=source.text("id")
    val diff=when {
        missing -> "連携先を確認してください"
        before==null -> "追加"
        else -> buildList {
            for((key,name) in listOf("title" to "件名","description" to "説明","due" to "期限"))
                if(source.text(key)!=before.text(key)) add(name)
            if(addAlert && !before.optBoolean("alarm"))add("通知")
        }.joinToString("・").let {if(it.isEmpty())"" else "更新　$it"}
    }
    val selectable= !missing && diff.isNotEmpty()
    fun verifyTask(task:JSONObject,current:JSONObject) {
        check(listOf("title","description","due").all {task.text(it)==current.text(it)}) {"タスクが更新されました。一覧を読み込み直してください"}
    }
}

private fun JSONObject.summary()=text("title")+"　"+text("due")

@Composable
fun CalendarPanel(m:Mobile,label:String) {
    val host=LocalContext.current
    val links=host.getSharedPreferences("calendar",0)
    val resolver=host.contentResolver
    val scope=rememberCoroutineScope()
    val reminders=label=="リマインダー" || label=="期限の通知を予約"
    var receiving by remember {mutableStateOf(!reminders)}
    var selection by remember {mutableStateOf("")}
    var options by remember {mutableStateOf<Map<String,String>>(emptyMap())}
    var rows by remember {mutableStateOf<List<CalendarChange>>(emptyList())}
    var selected by remember {mutableStateOf(emptySet<String>())}
    var changesOnly by remember {mutableStateOf(true)}
    var days by remember {mutableIntStateOf(90)}
    var recurring by remember {mutableStateOf(false)}
    val changes=rows.filter {it.selectable}
    val profile=m.profile
    var note by remember {mutableStateOf("")}
    fun clear(){rows=emptyList();selected=emptySet();note=""}
    var loading by remember {mutableStateOf(false)}
    var expanded by remember {mutableStateOf(false)}
    val prefix=m.profile+"."+selection+"."
    suspend fun applyChange(change:CalendarChange){
        val stale="連携先が更新されました。一覧を読み込み直してください"
        val task=if(receiving)change.before else change.source
        val event=if(receiving)change.source else change.before
        val id=task?.text("id")
        val key=event?.text("id")
        check(m.profile==profile && !m.locked && change.selectable){stale}
        if(key!=null)check(links.getString(prefix+key,null)==id){stale}
        else check(links.all.none {it.key.startsWith(prefix) && it.value==id}){stale}
        val original=m.send(native("edit").put("kind","task").put("id",id),profile).getJSONObject("values")
        if(task!=null)change.verifyTask(task,original)
        check(m.profile==profile && !m.locked){stale}
        if(receiving) {
            val now=withContext(Dispatchers.IO){ events(resolver,selection,key,alerts=reminders,recurring=recurring).singleOrNull() }
            check(now?.toString()==event?.toString() && m.profile==profile && !m.locked){stale}
            val next=JSONObject(original.toString())
            for(field in listOf("title","description","due"))next.put(field,change.source.text(field))
            val saved=m.send(native("save").put("kind","task").put("id",id).put("original",original).put("values",next),profile)
            links.edit().putString(prefix+key,saved.text("id")).apply()
        } else {
            withContext(Dispatchers.IO) {
                if(key!=null)check(events(resolver,selection,key).singleOrNull()?.toString()==event?.toString()){stale}
                val saved=writeEvent(resolver,selection,change.source,event,reminders)
                links.edit().putString(prefix+saved,id).apply()
            }
        }
    }
    fun run(action:suspend ()->Unit) {
        if(loading) return
        loading=true
        scope.launch {
            try { action() }
            catch(e:Exception) { note=e.message.orEmpty() }
            finally {loading=false}
        }
    }
    val request=rememberLauncherForActivityResult(RequestMultiplePermissions()) {permissions ->
        if(permissions.values.all {it}) run {
            options=withContext(Dispatchers.IO) { calendars(resolver,!receiving) }
            selection=options.keys.firstOrNull().orEmpty()
            note=if(selection.isEmpty()) "利用できるカレンダーがありません" else ""
        } else note="カレンダーの権限を確認してください"
    }
    Column(verticalArrangement=Arrangement.spacedBy(8.dp)) {
        OutlinedButton(onClick={expanded=!expanded}) {Text(label)}
        if(expanded) {
            Text(if(reminders)"通知付きの予定を取り込みます。書き出し時、通知のない予定には開始時の通知を追加します。完了状態は同期しません。" else "選択した期間の予定が対象です。")
            Text("名前・説明・期限を選んだ方向へ反映します。削除は同期しません。")
            if(!loading){
                Choice("同期の方向",if(receiving)"in" else "out",mapOf("in" to "タスクへ読み込む","out" to "端末に書き出す")) {
                    receiving=it=="in"
                    options=emptyMap()
                    clear()
                    selection=""
                }
                if(receiving){
                    Row(verticalAlignment=androidx.compose.ui.Alignment.CenterVertically){
                        Checkbox(recurring,{recurring=it;clear()})
                        Text("繰り返し予定も各回のタスクにする")
                    }
                    if(recurring)Text("各回の開始日時で区別します。時刻を変更した回は新規となる場合があります。繰り返し予定には書き戻しません。")
                }
                if(receiving)Choice("読み込み期間",days.toString(),mapOf("30" to "30日","90" to "90日","365" to "365日")) {days=it.toInt();clear()}
                if(options.isEmpty()) Button(onClick={request.launch(if(receiving)arrayOf(READ_CALENDAR) else arrayOf(READ_CALENDAR,WRITE_CALENDAR))}) {Text("アクセスを許可して一覧を開く")}
                else {
                    Choice("カレンダー",selection,options) {selection=it;clear()}
                    Button(onClick={run {
                        clear()
                        val tasks=m.send(native("home"),profile).rows("tasks")
                        val targets=tasks.associateBy { it.text("id") }
                        val mappings=links.all.filterKeys {it.startsWith(prefix)}.entries.associate {it.key.removePrefix(prefix) to it.value.toString()}
                        val reverse=mappings.entries.associate {it.value to it.key}
                        val preview=withContext(Dispatchers.IO){
                            if(receiving) events(resolver,selection,days=days,alerts=reminders,recurring=recurring).map {item->
                                val target=mappings[item.text("id")]
                                val before=target?.let {targets[it]}
                                CalendarChange(item,before,target!=null && before==null,false)
                            } else tasks.filter {it.text("due").isNotBlank() && reverse[it.text("id")]?.startsWith("occurrence.")!=true}.map {item->
                                val target=reverse[item.text("id")]
                                val before=target?.let {events(resolver,selection,it).singleOrNull()}
                                CalendarChange(item,before,target!=null && before==null,reminders)
                            }
                        }
                        check(m.profile==profile && !m.locked)
                        rows=preview
                        note="全 "+preview.size+"件　変更 "+preview.count{it.selectable}+"件　要確認 "+preview.count{it.missing}+"件"
                    }}) {Text("一覧を読み込む")}
                }
            }
            Text(note)
            if(loading)LinearProgressIndicator()
            if(rows.isNotEmpty()) {
                Row(verticalAlignment=androidx.compose.ui.Alignment.CenterVertically) {
                    Checkbox(changesOnly,{changesOnly=it})
                    Text("変更のある項目だけ表示")
                }
                TextButton(onClick={selected=if(selected.isEmpty())changes.map {it.id}.toSet() else emptySet()},enabled=changes.isNotEmpty() && !loading){
                    Text(if(selected.isEmpty())"変更をすべて選択" else "選択を解除")
                }
            }
            rows.filter {!changesOnly || it.diff.isNotEmpty()}.forEach { change ->
                OutlinedButton(onClick={
                    selected=if(change.id in selected)selected-change.id else selected+change.id
                },enabled=!loading && change.selectable,modifier=Modifier.fillMaxWidth()) {
                    Column(Modifier.fillMaxWidth()) {
                        Text((if(change.id in selected)"✓ " else "")+change.diff.ifEmpty {"変更なし"})
                        change.before?.let {Text("現在　"+it.summary(),style=MaterialTheme.typography.bodySmall)}
                        Text(change.source.summary())
                        val description=change.before?.text("description").orEmpty()
                        if(description!=change.source.text("description"))Text("説明　"+description+" → "+change.source.text("description"),style=MaterialTheme.typography.bodySmall)
                    }
                }
            }
            if(selected.isNotEmpty())Button(onClick={run {
                val chosen=rows.filter {it.id in selected}
                try {
                    for(row in chosen){
                        applyChange(row)
                        rows=rows-row
                        selected=selected-row.id
                    }
                    clear()
                    note=chosen.size.toString()+"件を反映しました"
                }finally {m.refresh()}
            }},enabled=!loading,modifier=Modifier.fillMaxWidth()) {Text("選択した "+selected.size+" 件を反映")}
        }
    }
}
