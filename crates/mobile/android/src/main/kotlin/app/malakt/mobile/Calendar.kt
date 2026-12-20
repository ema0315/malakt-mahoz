package app.malakt.mobile

import android.Manifest.permission.*
import android.content.ContentResolver
import android.content.ContentUris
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

private fun events(resolver:ContentResolver,calendar:String,id:String?=null):List<JSONObject> {
    val start=LocalDate.now().atStartOfDay(ZoneId.systemDefault())
    val filter=if(id==null) "dtstart>=? AND dtstart<?" else "_id=?"
    val args=if(id==null) arrayOf(calendar,start.toInstant().toEpochMilli().toString(),start.plusDays(90).toInstant().toEpochMilli().toString()) else arrayOf(calendar,id)
    val rows=mutableListOf<JSONObject>()
    resolver.query(Events.CONTENT_URI,arrayOf(Events._ID,Events.TITLE,Events.DESCRIPTION,Events.DTSTART,Events.ALL_DAY,Events.DTEND),
        "calendar_id=? AND deleted=0 AND rrule IS NULL AND rdate IS NULL AND original_id IS NULL AND $filter",args,"dtstart ASC")?.use { c ->
        while(c.moveToNext()) {
            val instant=Instant.ofEpochMilli(c.getLong(3))
            val due=if(c.getInt(4)==1) instant.atZone(ZoneOffset.UTC).toLocalDate().toString() else instant.atZone(ZoneId.systemDefault()).format(stamp)
            rows+=JSONObject().put("id",c.getString(0)).put("title",c.getString(1).orEmpty()).put("description",c.getString(2).orEmpty())
                .put("due",due).put("duration",c.getLong(5)-c.getLong(3))
        }
    }
    return rows
}

private fun writeEvent(resolver:ContentResolver,calendar:String,task:JSONObject,old:JSONObject?,remind:Boolean):String {
    val day=task.text("due").length==10
    val start=date(task.text("due"))
    val duration=if(day)86400000L else old?.optLong("duration")?.takeIf { it>0 } ?: 3600000L
    val fields=ContentValues().apply {
        put(Events.CALENDAR_ID,calendar.toLong())
        put(Events.TITLE,task.text("title"))
        put(Events.DESCRIPTION,task.text("description"))
        put(Events.DTSTART,start)
        put(Events.DTEND,start+duration)
        put(Events.ALL_DAY,if(day)1 else 0)
        put(Events.EVENT_TIMEZONE,if(day)"UTC" else ZoneId.systemDefault().id)
    }
    val id=if(old!=null) {
        val key=old.text("id")
        check(resolver.update(ContentUris.withAppendedId(Events.CONTENT_URI,key.toLong()),fields,"calendar_id=?",arrayOf(calendar))==1)
        key
    } else resolver.insert(Events.CONTENT_URI,fields)?.lastPathSegment ?: error("カレンダーに追加できませんでした")
    if(remind) {
        val exists=resolver.query(Reminders.CONTENT_URI,arrayOf(Reminders._ID),"event_id=? AND minutes=0",arrayOf(id),null)?.use {it.moveToFirst()} ?: false
        if(!exists) resolver.insert(Reminders.CONTENT_URI,ContentValues().apply {
            put(Reminders.EVENT_ID,id.toLong())
            put(Reminders.MINUTES,0)
            put(Reminders.METHOD,Reminders.METHOD_ALERT)
        }) ?: error("予定は保存済みです。通知を設定できませんでした")
    }
    return id
}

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
    var rows by remember {mutableStateOf<List<JSONObject>>(emptyList())}
    var note by remember {mutableStateOf("")}
    var loading by remember {mutableStateOf(false)}
    var expanded by remember {mutableStateOf(false)}
    val prefix=m.profile+"."+selection+"."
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
            Text(if(reminders)"選んだタスクを予定として登録し、開始時に通知します。" else "端末に登録されたカレンダーを利用します。今日から 90 日間の単発予定を取り込めます。")
            Text("選んだ項目だけ、名前・説明・期限を上書きします。削除は同期しません。")
            if(!reminders) Choice("同期の方向",if(receiving)"in" else "out",mapOf("in" to "タスクへ読み込む","out" to "端末に書き出す")) {
                receiving=it=="in"
                options=emptyMap()
                rows=emptyList()
                selection=""
            }
            if(options.isEmpty()) Button(onClick={request.launch(if(receiving)arrayOf(READ_CALENDAR) else arrayOf(READ_CALENDAR,WRITE_CALENDAR))}) {Text("アクセスを許可して一覧を開く")}
            else {
                Choice("カレンダー",selection,options) {selection=it;rows=emptyList()}
                Button(onClick={run {
                    rows=if(receiving) withContext(Dispatchers.IO) {events(resolver,selection)}
                         else m.send(native("home")).rows("tasks").filter {it.text("due").isNotBlank()}
                    note="対象 "+rows.size+" 件"
                }},enabled=!loading) {Text("一覧を読み込む")}
            }
            Text(note)
            rows.forEach { row ->
                val id=row.text("id")
                val target=if(receiving)links.getString(prefix+id,null) else links.all.entries.firstOrNull {it.key.startsWith(prefix) && it.value==id}?.key?.removePrefix(prefix)
                OutlinedButton(onClick={run {
                    if(receiving) {
                        val original=m.send(native("edit").put("kind","task").put("id",target)).getJSONObject("values")
                        val next=JSONObject(original.toString())
                        for(field in listOf("title","description","due")) next.put(field,row.text(field))
                        val task=m.send(native("save").put("kind","task").put("id",target).put("original",original).put("values",next))
                        links.edit().putString(prefix+id,task.text("id")).apply()
                    } else {
                        val event=withContext(Dispatchers.IO) {
                            val old=target?.let { events(resolver,selection,it).singleOrNull() ?: error("連携先を確認してください") }
                            writeEvent(resolver,selection,row,old,reminders)
                        }
                        links.edit().putString(prefix+event,id).apply()
                    }
                    rows=rows-row
                    note="反映しました"
                    m.refresh()
                }},enabled=!loading,modifier=Modifier.fillMaxWidth()) {Text((if(target==null)"追加　" else "更新　")+row.text("title")+" "+row.text("due"))}
            }
        }
    }
}
