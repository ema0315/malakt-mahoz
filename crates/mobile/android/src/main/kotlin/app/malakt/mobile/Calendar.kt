package app.malakt.mobile

import android.Manifest.permission.READ_CALENDAR
import android.Manifest.permission.WRITE_CALENDAR
import android.content.ContentProviderOperation
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.CalendarContract.Instances
import android.provider.CalendarContract.Reminders
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

private val minute = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm")
private val whole get() = ZoneId.systemDefault()

private fun millis(raw: String): Long =
    if (raw.length == 10) LocalDate.parse(raw).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
    else LocalDateTime.parse(raw.replace('T', ' '), minute).atZone(whole).toInstant().toEpochMilli()

private fun due(start: Long, day: Boolean): String {
    val at = Instant.ofEpochMilli(start)
    return if (day) at.atZone(ZoneOffset.UTC).toLocalDate().toString() else at.atZone(whole).format(minute)
}

private fun event(id: String, title: String?, about: String?, start: Long, end: Long, day: Boolean, alarm: Boolean) = json(
    "id" to id, "title" to title.orEmpty(), "description" to about.orEmpty(), "due" to due(start, day), "start" to start, "alarm" to alarm, "duration" to end - start,
)

private fun calendars(resolver: ContentResolver, write: Boolean): List<Pair<String, String>> {
    val made = mutableListOf<Pair<String, String>>()
    val least = if (write) Calendars.CAL_ACCESS_CONTRIBUTOR else Calendars.CAL_ACCESS_READ
    resolver.query(
        Calendars.CONTENT_URI, arrayOf(Calendars._ID, Calendars.CALENDAR_DISPLAY_NAME), "${Calendars.VISIBLE}=1 AND ${Calendars.CALENDAR_ACCESS_LEVEL}>=?",
        arrayOf(least.toString()), null,
    )?.use { rows -> while (rows.moveToNext()) made += rows.getString(0) to rows.getString(1).orEmpty() }
    return made
}

private fun occurrences(resolver: ContentResolver, calendar: String, days: Long, alerts: Boolean, key: String?): List<JSONObject> {
    val today = LocalDate.now()
    val zones = listOf(ZoneOffset.UTC, whole)
    val anchor = key?.substringAfterLast('.')?.toLongOrNull()
    val begin = anchor?.minus(60_000) ?: zones.minOf { today.atStartOfDay(it).toInstant().toEpochMilli() }
    val end = anchor?.plus(60_000) ?: zones.maxOf { today.plusDays(days).atStartOfDay(it).toInstant().toEpochMilli() }
    val uri = Instances.CONTENT_URI.buildUpon().appendPath(begin.toString()).appendPath(end.toString()).build()
    val columns = arrayOf(
        Instances.EVENT_ID, Instances.TITLE, Instances.DESCRIPTION, Instances.BEGIN, Instances.ALL_DAY, Instances.END, Instances.HAS_ALARM,
        Instances.RRULE, Instances.RDATE, Instances.ORIGINAL_ID, Instances.STATUS,
    )
    val made = mutableListOf<JSONObject>()
    resolver.query(uri, columns, "${Instances.CALENDAR_ID}=?", arrayOf(calendar), "${Instances.BEGIN} ASC")?.use { rows ->
        while (rows.moveToNext()) {
            val alarm = rows.getInt(6) != 0
            if (alerts && !alarm || rows.getInt(10) == Events.STATUS_CANCELED || rows.isNull(7) && rows.isNull(8) && rows.isNull(9)) continue
            val start = rows.getLong(3)
            val id = "occurrence.${rows.getString(0)}.$start"
            if (key != null && key != id) continue
            val day = rows.getInt(4) == 1
            val date = Instant.ofEpochMilli(start).atZone(if (day) ZoneOffset.UTC else whole).toLocalDate()
            if (key == null && (date < today || date >= today.plusDays(days))) continue
            made += event(id, rows.getString(1), rows.getString(2), start, rows.getLong(5), day, alarm)
        }
    }
    return made.distinctBy { it.text("id") }
}

internal fun events(resolver: ContentResolver, calendar: String, id: String? = null, days: Int = 90, alerts: Boolean = false, recurring: Boolean = false): List<JSONObject> {
    if (id?.startsWith("occurrence.") == true) return if (recurring) occurrences(resolver, calendar, days.toLong(), alerts, id) else emptyList()
    val today = LocalDate.now()
    fun edge(day: LocalDate, zone: ZoneId) = day.atStartOfDay(zone).toInstant().toEpochMilli().toString()
    val last = today.plusDays(days.toLong())
    val range = "((allDay=0 AND dtstart>=? AND dtstart<?) OR (allDay=1 AND dtstart>=? AND dtstart<?))"
    val args = if (id != null) arrayOf(calendar, id) else arrayOf(calendar, edge(today, whole), edge(last, whole), edge(today, ZoneOffset.UTC), edge(last, ZoneOffset.UTC))
    val columns = arrayOf(Events._ID, Events.TITLE, Events.DESCRIPTION, Events.DTSTART, Events.ALL_DAY, Events.DTEND, Events.HAS_ALARM)
    val made = mutableListOf<JSONObject>()
    resolver.query(
        Events.CONTENT_URI, columns, "calendar_id=? AND deleted=0 AND rrule IS NULL AND rdate IS NULL AND original_id IS NULL AND ${if (id == null) range else "_id=?"}",
        args, "${Events.DTSTART} ASC",
    )?.use { rows ->
        while (rows.moveToNext()) {
            val alarm = rows.getInt(6) != 0
            if (!alerts || alarm) made += event(rows.getString(0), rows.getString(1), rows.getString(2), rows.getLong(3), rows.getLong(5), rows.getInt(4) == 1, alarm)
        }
    }
    if (id == null && recurring) made += occurrences(resolver, calendar, days.toLong(), alerts, null)
    return made.sortedBy { it.optLong("start") }
}

internal fun writeEvent(resolver: ContentResolver, calendar: String, task: JSONObject, old: JSONObject?, remind: Boolean): String {
    val day = task.text("due").length == 10
    val start = millis(task.text("due"))
    val long = old?.optLong("duration")?.takeIf { it > 0 && day == (old.text("due").length == 10) } ?: if (day) 86_400_000L else 3_600_000L
    val values = ContentValues().apply {
        put(Events.CALENDAR_ID, calendar.toLong())
        if (remind) put(Events.HAS_ALARM, 1)
        put(Events.TITLE, task.text("title"))
        put(Events.DESCRIPTION, task.text("description"))
        put(Events.DTSTART, start)
        put(Events.DTEND, start + long)
        put(Events.ALL_DAY, if (day) 1 else 0)
        put(Events.EVENT_TIMEZONE, if (day) "UTC" else whole.id)
    }
    val id = old?.text("id")
    val steps = arrayListOf<ContentProviderOperation>()
    steps += if (id == null) ContentProviderOperation.newInsert(Events.CONTENT_URI).withValues(values).build()
    else ContentProviderOperation.newUpdate(Events.CONTENT_URI).withSelection(
        "_id=? AND calendar_id=? AND deleted=0 AND dtstart=? AND (title=? OR (title IS NULL AND ?='')) AND (description=? OR (description IS NULL AND ?='')) " +
            "AND rrule IS NULL AND rdate IS NULL AND original_id IS NULL",
        arrayOf(id, calendar, old.text("start"), old.text("title"), old.text("title"), old.text("description"), old.text("description")),
    ).withValues(values).withExpectedCount(1).build()
    if (remind && old?.optBoolean("alarm") != true) {
        val alarm = ContentProviderOperation.newInsert(Reminders.CONTENT_URI).withValue(Reminders.MINUTES, 0).withValue(Reminders.METHOD, Reminders.METHOD_ALERT)
        steps += (if (id == null) alarm.withValueBackReference(Reminders.EVENT_ID, 0) else alarm.withValue(Reminders.EVENT_ID, id.toLong())).build()
    }
    val done = resolver.applyBatch(CalendarContract.AUTHORITY, steps)
    return id ?: done.first().uri?.lastPathSegment ?: error("予定を保存できませんでした")
}

private val compared = listOf("title" to "件名", "description" to "説明", "due" to "期限")

internal class CalendarChange(val source: JSONObject, val before: JSONObject?, val missing: Boolean, alert: Boolean) {
    val id = source.text("id")
    val diff = if (before == null) "追加" else (compared.filter { source.text(it.first) != before.text(it.first) }.map { it.second } +
        if (alert && !before.optBoolean("alarm")) listOf("通知") else emptyList()).joinToString("・")
    val open get() = !missing && diff.isNotEmpty()
}

private class CalendarPlan(private val m: Mobile, context: Context) {
    private val resolver = context.contentResolver
    private val links = context.getSharedPreferences("calendar", 0)
    private var profile = ""
    var calendars by mutableStateOf(emptyList<Pair<String, String>>())
        private set
    var rows by mutableStateOf<List<CalendarChange>?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var chosen by mutableStateOf(emptySet<String>())
    var fault by mutableStateOf("")
    var changed by mutableStateOf(true)
    var selection by mutableStateOf("")
        private set
    var receiving by mutableStateOf(true)
        private set
    var alerts by mutableStateOf(false)
        private set
    var recurring by mutableStateOf(false)
        private set
    var days by mutableIntStateOf(90)
        private set

    val open get() = rows.orEmpty().filter { it.open }
    val missing get() = rows.orEmpty().count { it.missing }
    val shown get() = rows.orEmpty().filter { !changed || it.missing || it.diff.isNotEmpty() }
    private val prefix get() = "$profile.$selection."
    private val stale get() = IllegalStateException("読み込んだあとで変わりました。読み込み直してください")

    fun clear() {
        rows = null
        chosen = emptySet()
        fault = ""
    }

    fun set(selection: String = this.selection, alerts: Boolean = this.alerts, recurring: Boolean = this.recurring, days: Int = this.days) {
        this.selection = selection
        this.alerts = alerts
        this.recurring = recurring
        this.days = days
        clear()
    }

    fun start(receive: Boolean) = run {
        receiving = receive
        clear()
        calendars = withContext(Dispatchers.IO) { calendars(resolver, !receive) }
        if (calendars.none { it.first == selection }) selection = calendars.firstOrNull()?.first.orEmpty()
        check(calendars.isNotEmpty()) { "カレンダーがありません" }
    }

    fun refuse() { fault = "カレンダーへのアクセスを許可してください" }

    fun read() = run {
        clear()
        profile = m.profile
        val tasks = m.send(native("home"), profile).rows("tasks")
        val known = tasks.associateBy { it.text("id") }
        val linked = links.all.filterKeys { it.startsWith(prefix) }.entries.associate { it.key.removePrefix(prefix) to it.value.toString() }
        val back = linked.entries.associate { it.value to it.key }
        val made = withContext(Dispatchers.IO) {
            if (receiving) events(resolver, selection, days = days, alerts = alerts, recurring = recurring).map { item ->
                val target = linked[item.text("id")]
                val before = target?.let { known[it] }
                CalendarChange(item, before, target != null && before == null, false)
            } else tasks.filter { it.text("due").isNotEmpty() && back[it.text("id")]?.startsWith("occurrence.") != true }.map { item ->
                val target = back[item.text("id")]
                val before = target?.let { events(resolver, selection, it).singleOrNull() }
                CalendarChange(item, before, target != null && before == null, alerts)
            }
        }
        if (m.profile == profile && !m.locked) rows = made
    }

    fun apply() = run {
        val picked = rows.orEmpty().filter { it.id in chosen }
        try {
            for (row in picked) {
                put(row)
                rows = rows?.minus(row)
                chosen = chosen - row.id
            }
            clear()
            m.say("${picked.size} 件を反映しました")
        } finally { m.run { m.load() } }
    }

    private suspend fun put(row: CalendarChange) {
        val task = if (receiving) row.before else row.source
        val event = if (receiving) row.source else row.before
        val id = task?.text("id")
        val key = event?.text("id")
        if (m.profile != profile || m.locked || !row.open) throw stale
        if (key != null && links.getString(prefix + key, null) != id) throw stale
        if (key == null && links.all.any { it.key.startsWith(prefix) && it.value == id }) throw stale
        val original = m.send(native("edit", "kind" to "task", "id" to id), profile).obj("values")
        if (task != null && compared.any { task.text(it.first) != original.text(it.first) } || m.profile != profile || m.locked) throw stale
        if (receiving) {
            val now = withContext(Dispatchers.IO) { events(resolver, selection, key, alerts = alerts, recurring = recurring).singleOrNull() }
            if (now?.toString() != event?.toString() || m.profile != profile || m.locked) throw stale
            val values = compared.fold(original) { made, (field, _) -> made.with(field to row.source.text(field)) }
            val saved = m.send(native("save", "kind" to "task", "id" to id, "original" to original, "values" to values), profile)
            links.edit().putString(prefix + key, saved.text("id")).apply()
        } else withContext(Dispatchers.IO) {
            if (key != null && events(resolver, selection, key).singleOrNull()?.toString() != event.toString()) throw stale
            links.edit().putString(prefix + writeEvent(resolver, selection, row.source, event, alerts), id).apply()
        }
    }

    private fun run(block: suspend () -> Unit) {
        if (busy || m.locked) return
        busy = true
        fault = ""
        m.scope.launch {
            try { block() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: "同期できませんでした" }
            finally { busy = false }
        }
    }
}

@Composable
fun CalendarSetting(m: Mobile) {
    val context = LocalContext.current
    val plan = remember(m.profile) { CalendarPlan(m, context) }
    var wanted by remember { mutableStateOf(true) }
    val ask = rememberLauncherForActivityResult(RequestMultiplePermissions()) { given -> if (given.values.all { it }) plan.start(wanted) else plan.refuse() }
    fun allowed(receive: Boolean) = (if (receive) listOf(READ_CALENDAR) else listOf(READ_CALENDAR, WRITE_CALENDAR)).all { context.checkSelfPermission(it) == PERMISSION_GRANTED }
    fun start(receive: Boolean) {
        wanted = receive
        if (allowed(receive)) plan.start(receive) else ask.launch(if (receive) arrayOf(READ_CALENDAR) else arrayOf(READ_CALENDAR, WRITE_CALENDAR))
    }
    LaunchedEffect(plan) { if (allowed(true)) plan.start(true) }
    Stack(Modifier.fillMaxWidth().testTag("calendar")) {
        if (plan.calendars.isEmpty()) Btn("連携", "calendar-sync", size = Big.S, tag = "calendar-start", busy = plan.busy) { start(true) }
        else {
            Wrap {
                Select(plan.calendars.firstOrNull { it.first == plan.selection }?.second ?: "未選択", tag = "calendar-list", tip = "カレンダー", icon = "calendar", small = true, enabled = !plan.busy) { at ->
                    m.layers.menu(at, plan.calendars.map { (id, name) -> Choice(name, checked = id == plan.selection) { plan.set(selection = id) } })
                }
                Line(gap = s(1)) {
                    Chip("取り込む", plan.receiving, icon = "download", tag = "calendar-in") { start(true) }
                    Chip("書き出す", !plan.receiving, icon = "upload", tag = "calendar-out") { start(false) }
                }
                if (plan.receiving) {
                    Select("${plan.days} 日", tag = "calendar-days", tip = "期間", small = true, enabled = !plan.busy) { at ->
                        m.layers.menu(at, listOf(30, 90, 365).map { days -> Choice("$days 日", checked = days == plan.days) { plan.set(days = days) } })
                    }
                    Chip("繰り返し", plan.recurring, icon = "repeat", tag = "calendar-repeat") { plan.set(recurring = !plan.recurring) }
                }
                Chip("通知付き", plan.alerts, icon = "bell", tag = "calendar-alerts") { plan.set(alerts = !plan.alerts) }
                Btn("読み込む", "refresh-cw", size = Big.S, tag = "calendar-read", enabled = plan.selection.isNotEmpty(), busy = plan.busy) { plan.read() }
            }
            plan.rows?.let { rows -> Changes(plan, rows) }
        }
        if (plan.fault.isNotEmpty()) Txt(plan.fault, Modifier.testTag("fault"), Size.XS, C.danger)
    }
}

private fun summary(row: JSONObject) = listOf(row.text("title"), row.text("due")).filter { it.isNotEmpty() }.joinToString(" · ")

@Composable
private fun Changes(plan: CalendarPlan, rows: List<CalendarChange>) {
    Wrap {
        Quiet("変更 ${plan.open.size} 件" + if (plan.missing > 0) " · 連携先なし ${plan.missing} 件" else "")
        if (rows.size > plan.open.size) Chip("変更だけ", plan.changed, tag = "calendar-changed") { plan.changed = !plan.changed }
        if (plan.open.isNotEmpty()) Btn(if (plan.chosen.isEmpty()) "すべて選ぶ" else "選択を外す", fill = Fill.Ghost, size = Big.S, tag = "calendar-all") {
            plan.chosen = if (plan.chosen.isEmpty()) plan.open.map { it.id }.toSet() else emptySet()
        }
    }
    Stack(Modifier.fillMaxWidth(), s(.5f)) {
        for (row in plan.shown) key(row.id) {
            val on = row.id in plan.chosen
            val toggle = { plan.chosen = if (on) plan.chosen - row.id else plan.chosen + row.id }
            Row(
                Modifier.fillMaxWidth().alpha(if (row.open) 1f else .6f).press("calendar-row:${row.id}", summary(row.source), row.open && !plan.busy, corner = Round.md, run = toggle).padding(s(1)),
                Arrangement.spacedBy(s(2)), Alignment.Top,
            ) {
                Check(on, tip = row.source.text("title"), tag = "calendar-check:${row.id}", small = true) { if (row.open) toggle() }
                Stack(Modifier.weight(1f), s(.5f)) {
                    Txt(summary(row.source))
                    val before = row.before
                    if (before != null && summary(before) != summary(row.source)) Quiet("今の内容　${summary(before)}")
                    if (before != null && before.text("description") != row.source.text("description")) Quiet("説明　${before.text("description")} → ${row.source.text("description")}", lines = 3)
                }
                Txt(if (row.missing) "連携先なし" else row.diff.ifEmpty { "変更なし" }, size = Size.XS, color = if (row.missing) C.danger else C.mutedText)
            }
        }
    }
    if (plan.chosen.isNotEmpty()) Line(Modifier.fillMaxWidth()) {
        Push()
        Btn("${plan.chosen.size} 件を反映", fill = Fill.Primary, size = Big.S, tag = "calendar-apply", busy = plan.busy) { plan.apply() }
    }
}
