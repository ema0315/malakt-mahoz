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
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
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
import org.json.JSONArray
import org.json.JSONObject

private val minute = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm")
private val whole get() = ZoneId.systemDefault()

private fun millis(raw: String): Long =
    if (raw.length == 10) LocalDate.parse(raw).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
    else LocalDateTime.parse(raw.replace('T', ' '), minute).atZone(whole).toInstant().toEpochMilli()

private fun moment(at: Long, day: Boolean): String {
    val instant = Instant.ofEpochMilli(at)
    return if (day) instant.atZone(ZoneOffset.UTC).toLocalDate().toString() else instant.atZone(whole).format(minute)
}

private class Shelf(val id: String, val name: String, val writable: Boolean)

internal data class CalendarPair(val calendar: String, val space: String)

private fun calendars(resolver: ContentResolver): List<Shelf> {
    val made = mutableListOf<Shelf>()
    resolver.query(
        Calendars.CONTENT_URI, arrayOf(Calendars._ID, Calendars.CALENDAR_DISPLAY_NAME, Calendars.CALENDAR_ACCESS_LEVEL),
        "${Calendars.VISIBLE}=1 AND ${Calendars.CALENDAR_ACCESS_LEVEL}>=?", arrayOf(Calendars.CAL_ACCESS_READ.toString()), null,
    )?.use { rows -> while (rows.moveToNext()) made += Shelf(rows.getString(0), rows.getString(1).orEmpty(), rows.getInt(2) >= Calendars.CAL_ACCESS_CONTRIBUTOR) }
    return made
}

internal fun events(resolver: ContentResolver, calendar: String, id: String? = null): List<JSONObject> {
    val today = LocalDate.now()
    fun edge(day: LocalDate, zone: ZoneId) = day.atStartOfDay(zone).toInstant().toEpochMilli().toString()
    val last = today.plusDays(90)
    val range = "((allDay=0 AND dtstart>=? AND dtstart<?) OR (allDay=1 AND dtstart>=? AND dtstart<?))"
    val args = if (id != null) arrayOf(calendar, id) else arrayOf(calendar, edge(today, whole), edge(last, whole), edge(today, ZoneOffset.UTC), edge(last, ZoneOffset.UTC))
    val columns = arrayOf(Events._ID, Events.TITLE, Events.DESCRIPTION, Events.DTSTART, Events.ALL_DAY, Events.DTEND)
    val made = mutableListOf<JSONObject>()
    resolver.query(
        Events.CONTENT_URI, columns, "calendar_id=? AND deleted=0 AND rrule IS NULL AND rdate IS NULL AND original_id IS NULL AND ${if (id == null) range else "_id=?"}",
        args, "${Events.DTSTART} ASC",
    )?.use { rows ->
        while (rows.moveToNext()) {
            val start = rows.getLong(3)
            val day = rows.getInt(4) == 1
            val end = maxOf(start, if (day) rows.getLong(5) - 1 else rows.getLong(5))
            made += json(
                "id" to rows.getString(0), "title" to rows.getString(1).orEmpty(), "description" to rows.getString(2).orEmpty(),
                "start" to moment(start, day), "due" to moment(end, day),
            )
        }
    }
    return made
}

internal fun writeEvent(resolver: ContentResolver, calendar: String, entry: JSONObject, id: String): String {
    val day = entry.text("start").length == 10
    val values = ContentValues().apply {
        put(Events.CALENDAR_ID, calendar.toLong())
        put(Events.TITLE, entry.text("title"))
        put(Events.DESCRIPTION, entry.text("description"))
        put(Events.DTSTART, millis(entry.text("start")))
        put(Events.DTEND, millis(entry.text("due")) + if (day) 86_400_000L else 0L)
        put(Events.ALL_DAY, if (day) 1 else 0)
        put(Events.EVENT_TIMEZONE, if (day) "UTC" else whole.id)
    }
    val step = if (id.isEmpty()) ContentProviderOperation.newInsert(Events.CONTENT_URI).withValues(values).build()
    else ContentProviderOperation.newUpdate(Events.CONTENT_URI).withSelection("_id=? AND calendar_id=? AND deleted=0", arrayOf(id, calendar)).withValues(values).withExpectedCount(1).build()
    val done = resolver.applyBatch(CalendarContract.AUTHORITY, arrayListOf(step))
    return id.ifEmpty { done.first().uri?.lastPathSegment ?: error("予定を保存できませんでした") }
}

private class CalendarPlan(private val m: Mobile, context: Context) {
    private val resolver = context.contentResolver
    private val links = context.getSharedPreferences("calendar", 0)
    private val shelf = context.getSharedPreferences("agenda", 0)
    private val profile = m.profile
    var pairs by mutableStateOf(shelf.getString(profile, null)?.let { json("pairs" to JSONArray(it)).rows("pairs") }.orEmpty().map { CalendarPair(it.text("calendar"), it.text("space")) })
        private set
    var calendars by mutableStateOf(emptyList<Shelf>())
        private set
    var places by mutableStateOf(emptyList<JSONObject>())
        private set
    var busy by mutableStateOf(false)
        private set
    var fault by mutableStateOf("")
        private set

    val free get() = calendars.filter { place -> pairs.none { it.calendar == place.id } }
    val ready get() = pairs.any { calendar(it) != null && space(it).isNotEmpty() }
    fun calendar(pair: CalendarPair) = calendars.firstOrNull { it.id == pair.calendar }
    fun space(pair: CalendarPair) = places.firstOrNull { it.text("id") == pair.space }?.text("name").orEmpty()

    private fun keep(next: List<CalendarPair>) {
        pairs = next
        shelf.edit().putString(profile, JSONArray(next.map { json("calendar" to it.calendar, "space" to it.space) }).toString()).apply()
    }

    private fun ties(calendar: String) = "$profile.$calendar.".let { prefix ->
        links.all.filterKeys { it.startsWith(prefix) }.entries.associate { it.key.removePrefix(prefix) to it.value.toString() }
    }

    private suspend fun look() {
        places = m.send(native("agenda_places"), profile).rows("places")
        calendars = withContext(Dispatchers.IO) { calendars(resolver) }
    }

    fun start() = run { look() }

    fun refuse() { fault = "カレンダーへのアクセスを許可してください" }

    fun add() = run {
        look()
        check(calendars.isNotEmpty()) { "カレンダーがありません" }
        (free.firstOrNull { it.writable } ?: free.firstOrNull())?.let { keep(pairs + CalendarPair(it.id, "")) }
    }

    fun put(pair: CalendarPair, next: CalendarPair) { if (!busy) keep(pairs.map { if (it == pair) next else it }) }

    fun remove(pair: CalendarPair) {
        if (busy) return
        keep(pairs - pair)
        fault = ""
    }

    fun sync() = run {
        look()
        var added = 0
        var updated = 0
        try {
            for (pair in pairs) {
                val calendar = calendar(pair) ?: continue
                if (space(pair).isEmpty()) continue
                val made = sync(pair, calendar)
                added += made.optInt("added")
                updated += made.optInt("updated")
            }
        } finally { m.run { m.load() } }
        m.say(listOfNotNull("追加 $added 件".takeIf { added > 0 }, "更新 $updated 件".takeIf { updated > 0 }).joinToString(" · ").ifEmpty { "変更なし" })
    }

    private suspend fun sync(pair: CalendarPair, calendar: Shelf): JSONObject = withContext(Dispatchers.IO) {
        val known = ties(pair.calendar)
        val near = events(resolver, pair.calendar)
        val seen = near.map { it.text("id") }.toSet()
        val found = near + known.keys.filter { it !in seen && it.toLongOrNull() != null }.flatMap { events(resolver, pair.calendar, it) }
        val elsewhere = pairs.filter { it.calendar != pair.calendar }.flatMap { other ->
            ties(other.calendar).filterKeys { it.toLongOrNull() != null && events(resolver, other.calendar, it).isNotEmpty() }.values
        }
        val made = m.send(
            native(
                "agenda", "kind" to "event", "workspace" to pair.space, "writable" to calendar.writable, "items" to found,
                "links" to json(*known.toList().toTypedArray()), "elsewhere" to elsewhere,
            ),
            profile,
        )
        val prefix = "$profile.${pair.calendar}."
        links.edit().apply { for ((key, link) in made.map("links")) putString(prefix + key, link) }.apply()
        for (write in made.rows("writes")) {
            val id = write.text("id")
            if (id.isNotEmpty() && events(resolver, pair.calendar, id).isEmpty()) continue
            links.edit().putString(prefix + writeEvent(resolver, pair.calendar, write.obj("entry"), id), write.text("link")).apply()
        }
        made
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
    val needs = arrayOf(READ_CALENDAR, WRITE_CALENDAR)
    fun allowed() = needs.all { context.checkSelfPermission(it) == PERMISSION_GRANTED }
    val ask = rememberLauncherForActivityResult(RequestMultiplePermissions()) { given -> if (given.values.all { it }) plan.add() else plan.refuse() }
    LaunchedEffect(plan) { if (plan.pairs.isNotEmpty() && allowed()) plan.start() }
    Stack(Modifier.fillMaxWidth().testTag("calendar"), s(3)) {
        for (pair in plan.pairs) key(pair.calendar) { Tie(m, plan, pair) }
        Wrap {
            val none = plan.pairs.isEmpty()
            if (!none) Btn("同期する", "refresh-cw", size = Big.S, tag = "calendar-sync", enabled = plan.ready, busy = plan.busy) { plan.sync() }
            Btn(
                if (none) "連携" else "追加", if (none) "calendar-sync" else "plus", fill = if (none) Fill.Framed else Fill.Ghost, size = Big.S, tag = "calendar-start",
                enabled = !plan.busy && (plan.calendars.isEmpty() || plan.free.isNotEmpty()),
            ) { if (allowed()) plan.add() else ask.launch(needs) }
        }
        if (plan.fault.isNotEmpty()) Txt(plan.fault, Modifier.testTag("fault"), Size.XS, C.danger)
    }
}

@Composable
private fun Tie(m: Mobile, plan: CalendarPlan, pair: CalendarPair) {
    val id = pair.calendar
    val name = plan.calendar(pair)?.name ?: "未選択"
    Stack(Modifier.fillMaxWidth(), s(1.5f)) {
        Line(Modifier.fillMaxWidth()) {
            Box(Modifier.weight(1f)) {
                Select(name, tag = "calendar-list:$id", tip = "カレンダー", icon = "calendar", small = true, enabled = !plan.busy) { at ->
                    m.layers.menu(at, plan.calendars.map { one ->
                        val mine = one.id == id
                        Choice(one.name, checked = mine, enabled = mine || one in plan.free) { plan.put(pair, pair.copy(calendar = one.id)) }
                    })
                }
            }
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.XS, tip = "連携を外す", tag = "calendar-remove:$id", enabled = !plan.busy) {
                m.layers.dialog("連携を外す") { layer ->
                    Quiet("「$name」の連携を外していいですか？タスクと予定は残ります。", size = Size.SM)
                    Foot {
                        Btn("いいえ", fill = Fill.Ghost) { m.layers.close(layer) }
                        Btn("はい", fill = Fill.Danger, tag = "confirm") {
                            m.layers.close(layer)
                            plan.remove(pair)
                        }
                    }
                }
            }
        }
        Line(Modifier.fillMaxWidth()) {
            Icon("arrow-up-down", size = rem(.875f), tint = C.mutedText)
            Select(plan.space(pair).ifEmpty { "ワークスペース" }, tag = "calendar-space:$id", tip = "ワークスペース", icon = "folder", small = true, enabled = !plan.busy) { at ->
                m.layers.menu(at, plan.places.map { one -> Choice(one.text("name"), checked = one.text("id") == pair.space) { plan.put(pair, pair.copy(space = one.text("id"))) } })
            }
        }
    }
}
