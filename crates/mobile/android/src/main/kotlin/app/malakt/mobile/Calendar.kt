package app.malakt.mobile

import android.Manifest.permission.READ_CALENDAR
import android.Manifest.permission.WRITE_CALENDAR
import android.content.ContentProviderOperation
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.net.Uri
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.CalendarContract.Instances
import android.provider.CalendarContract.Reminders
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
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

private val minute = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm")
private const val DAY = 86_400_000L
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

private fun round(key: String): Pair<Long, String>? = key.split('.').takeIf { it.size == 3 && it[0] == "occurrence" }?.let { (it[1].toLongOrNull() ?: return null) to it[2] }

private fun ContentResolver.column(from: Uri, name: String, where: String, vararg args: String): List<String> =
    query(from, arrayOf(name), where, args, null)?.use { rows -> buildList { while (rows.moveToNext()) add(rows.getString(0)) } }.orEmpty()

private fun alive(resolver: ContentResolver, calendar: String, key: String) =
    resolver.column(Events.CONTENT_URI, Events._ID, "calendar_id=? AND deleted=0 AND _id=?", calendar, round(key)?.second ?: key).isNotEmpty()

private class Seen(val key: String, val event: String, val series: String?, val start: Long, val item: JSONObject)

private fun read(resolver: ContentResolver, from: Uri, single: Boolean, where: String, calendar: String): List<Seen> {
    val columns = if (single) arrayOf(Events._ID, Events.TITLE, Events.DESCRIPTION, Events.DTSTART, Events.ALL_DAY, Events.DTEND)
    else arrayOf(Instances.EVENT_ID, Events.TITLE, Events.DESCRIPTION, Instances.BEGIN, Events.ALL_DAY, Instances.END, Events.ORIGINAL_ID, Events.ORIGINAL_INSTANCE_TIME)
    val made = mutableListOf<Seen>()
    resolver.query(from, columns, "calendar_id=? AND $where", arrayOf(calendar), "${columns[3]} ASC")?.use { rows ->
        while (rows.moveToNext()) {
            val event = rows.getString(0)
            val start = rows.getLong(3)
            val day = rows.getInt(4) == 1
            val end = maxOf(start, if (day) rows.getLong(5) - 1 else rows.getLong(5))
            val series = if (single) null else rows.getString(6) ?: event
            val key = if (series == null) event else "occurrence.${if (rows.isNull(6)) start else rows.getLong(7)}.$series"
            made += Seen(
                key, event, series, start,
                json("id" to key, "title" to rows.getString(1).orEmpty(), "description" to rows.getString(2).orEmpty(), "start" to moment(start, day), "due" to moment(end, day)),
            )
        }
    }
    return made
}

private fun seen(resolver: ContentResolver, calendar: String, links: Set<String>): List<Seen> {
    val today = LocalDate.now()
    fun edge(day: LocalDate, zone: ZoneId = whole) = day.atStartOfDay(zone).toInstant().toEpochMilli()
    fun coming(one: Seen) = one.item.text("start").take(10) >= today.toString()
    val known = links.mapNotNull(String::toLongOrNull).joinToString(",")
    val made = read(
        resolver, Events.CONTENT_URI, true,
        "deleted=0 AND rrule IS NULL AND rdate IS NULL AND original_id IS NULL AND ((allDay=0 AND dtstart>=${edge(today)}) OR (allDay=1 AND dtstart>=${edge(today, ZoneOffset.UTC)}) OR _id IN ($known))",
        calendar,
    ).toMutableList()
    val series = resolver.column(Events.CONTENT_URI, Events._ID, "calendar_id=? AND deleted=0 AND (rrule IS NOT NULL OR rdate IS NOT NULL)", calendar).toSet()
    if (series.isEmpty()) return made
    val current = resolver.column(
        Events.CONTENT_URI, Events._ID, "calendar_id=? AND deleted=0 AND (rrule IS NOT NULL OR rdate IS NOT NULL) AND (lastDate IS NULL OR lastDate>=${edge(today.minusDays(1))})", calendar,
    ).toSet()
    fun rounds(from: Long, to: Long) = read(
        resolver, Instances.CONTENT_URI.buildUpon().appendPath("$from").appendPath("$to").build(), false,
        "(rrule IS NOT NULL OR rdate IS NOT NULL OR original_id IS NOT NULL) AND (eventStatus IS NULL OR eventStatus<>${Events.STATUS_CANCELED})", calendar,
    )
    val first = links.mapNotNull { round(it)?.first }.minOrNull()?.minus(DAY) ?: Long.MAX_VALUE
    var found = rounds(minOf(first, edge(today.minusDays(1))), edge(today.plusYears(1)))
    if (current.any { id -> found.none { it.series == id && coming(it) } }) found = found + rounds(edge(today.plusYears(1)), edge(today.plusYears(4)))
    val next = found.filter(::coming).distinctBy(Seen::series).map(Seen::key).toSet()
    return made + found.filter { it.series in series && (it.key in next || it.key in links) }.distinctBy(Seen::key)
}

internal fun events(resolver: ContentResolver, calendar: String, links: Set<String> = emptySet()): List<JSONObject> {
    val found = seen(resolver, calendar, links)
    val rings = mutableMapOf<String, List<Int>>()
    if (found.isNotEmpty()) resolver.query(
        Reminders.CONTENT_URI, arrayOf(Reminders.EVENT_ID, Reminders.MINUTES), "${Reminders.MINUTES}>=0", null, null,
    )?.use { rows -> while (rows.moveToNext()) rings.merge(rows.getString(0), listOf(rows.getInt(1)), List<Int>::plus) }
    return found.map { it.item.with("alarms" to JSONArray(rings[it.event].orEmpty())) }
}

private fun named(resolver: ContentResolver, series: String): Boolean {
    val columns = arrayOf(Events._SYNC_ID, Calendars.ACCOUNT_NAME, Calendars.ACCOUNT_TYPE)
    val (sync, name, type) = resolver.query(Events.CONTENT_URI, columns, "_id=?", arrayOf(series), null)?.use { rows ->
        if (rows.moveToFirst()) List(3) { rows.getString(it) } else null
    } ?: return false
    if (sync != null) return true
    if (type != CalendarContract.ACCOUNT_TYPE_LOCAL) return false
    val uri = Events.CONTENT_URI.buildUpon().appendPath(series).appendQueryParameter(CalendarContract.CALLER_IS_SYNCADAPTER, "true")
        .appendQueryParameter(Calendars.ACCOUNT_NAME, name).appendQueryParameter(Calendars.ACCOUNT_TYPE, type).build()
    return resolver.update(uri, ContentValues().apply { put(Events._SYNC_ID, UUID.randomUUID().toString()) }, null, null) == 1
}

internal fun writeEvent(resolver: ContentResolver, calendar: String, entry: JSONObject, id: String, alarms: List<Int> = emptyList()): String {
    val day = entry.text("start").length == 10
    val start = millis(entry.text("start"))
    val end = millis(entry.text("due")) + if (day) DAY else 0L
    val values = ContentValues().apply {
        put(Events.TITLE, entry.text("title"))
        put(Events.DESCRIPTION, entry.text("description"))
        put(Events.DTSTART, start)
        put(Events.ALL_DAY, if (day) 1 else 0)
        put(Events.EVENT_TIMEZONE, if (day) "UTC" else whole.id)
    }
    val part = round(id)
    val event = if (part == null) id else {
        val (at, series) = part
        resolver.column(Events.CONTENT_URI, Events._ID, "calendar_id=? AND deleted=0 AND original_id=? AND originalInstanceTime=?", calendar, series, "$at").firstOrNull() ?: run {
            if (!named(resolver, series)) return ""
            values.put(Events.ORIGINAL_INSTANCE_TIME, at)
            values.put(Events.DURATION, if (day) "P${(end - start) / DAY}D" else "P${(end - start) / 1000}S")
            resolver.insert(Events.CONTENT_EXCEPTION_URI.buildUpon().appendPath(series).build(), values) ?: error(tr("予定を保存できませんでした"))
            return id
        }
    }
    values.put(Events.DTEND, end)
    val steps = arrayListOf(
        if (event.isEmpty()) ContentProviderOperation.newInsert(Events.CONTENT_URI).withValues(values).withValue(Events.CALENDAR_ID, calendar.toLong()).build()
        else ContentProviderOperation.newUpdate(Events.CONTENT_URI).withSelection("_id=? AND calendar_id=? AND deleted=0", arrayOf(event, calendar)).withValues(values).withExpectedCount(1).build(),
    )
    for (before in alarms) steps += ContentProviderOperation.newInsert(Reminders.CONTENT_URI).withValueBackReference(Reminders.EVENT_ID, 0)
        .withValue(Reminders.MINUTES, before).withValue(Reminders.METHOD, Reminders.METHOD_ALERT).build()
    val done = resolver.applyBatch(CalendarContract.AUTHORITY, steps)
    return id.ifEmpty { done.first().uri?.lastPathSegment ?: error(tr("予定を保存できませんでした")) }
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

    fun refuse() { fault = tr("カレンダーへのアクセスを許可してください") }

    fun add() = run {
        look()
        check(calendars.isNotEmpty()) { tr("カレンダーがありません") }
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
        m.say(listOfNotNull(tr("追加 {n} 件", "n" to added).takeIf { added > 0 }, tr("更新 {n} 件", "n" to updated).takeIf { updated > 0 }).joinToString(" · ").ifEmpty { tr("変更なし") })
    }

    private suspend fun sync(pair: CalendarPair, calendar: Shelf): JSONObject = withContext(Dispatchers.IO) {
        val known = ties(pair.calendar)
        val found = events(resolver, pair.calendar, known.keys)
        val elsewhere = pairs.filter { it.calendar != pair.calendar }.flatMap { other ->
            ties(other.calendar).filterKeys { alive(resolver, other.calendar, it) }.values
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
            if (id.isNotEmpty() && !alive(resolver, pair.calendar, id)) continue
            val rings = write.getJSONArray("alarms").let { all -> List(all.length(), all::getInt) }
            val written = writeEvent(resolver, pair.calendar, write.obj("entry"), id, rings)
            if (written.isNotEmpty()) links.edit().putString(prefix + written, write.text("link")).apply()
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
            catch (failure: Exception) { fault = failure.message ?: tr("同期できませんでした") }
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
            if (!none) Btn(tr("同期する"), "refresh-cw", size = Big.S, tag = "calendar-sync", enabled = plan.ready, busy = plan.busy) { plan.sync() }
            Btn(
                if (none) tr("連携", "button") else tr("追加"), if (none) "calendar-sync" else "plus", fill = if (none) Fill.Framed else Fill.Ghost, size = Big.S, tag = "calendar-start",
                enabled = !plan.busy && (plan.calendars.isEmpty() || plan.free.isNotEmpty()),
            ) { if (allowed()) plan.add() else ask.launch(needs) }
        }
        if (plan.fault.isNotEmpty()) Txt(plan.fault, Modifier.testTag("fault"), Size.XS, C.danger)
    }
}

@Composable
private fun Tie(m: Mobile, plan: CalendarPlan, pair: CalendarPair) {
    val id = pair.calendar
    val name = plan.calendar(pair)?.name ?: tr("未選択")
    Stack(Modifier.fillMaxWidth(), s(1.5f)) {
        Line(Modifier.fillMaxWidth()) {
            Box(Modifier.weight(1f)) {
                Select(name, tag = "calendar-list:$id", tip = tr("カレンダー"), icon = "calendar", small = true, enabled = !plan.busy) { at ->
                    m.layers.menu(at, plan.calendars.map { one ->
                        val mine = one.id == id
                        Choice(one.name, checked = mine, enabled = mine || one in plan.free) { plan.put(pair, pair.copy(calendar = one.id)) }
                    })
                }
            }
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.XS, tip = tr("連携を外す"), tag = "calendar-remove:$id", enabled = !plan.busy) {
                m.layers.dialog(tr("連携を外す")) { layer ->
                    Quiet(tr("「{name}」の連携を外していいですか？タスクと予定は残ります。", "name" to name), size = Size.SM)
                    Foot {
                        Btn(tr("いいえ"), fill = Fill.Ghost) { m.layers.close(layer) }
                        Btn(tr("はい"), fill = Fill.Danger, tag = "confirm") {
                            m.layers.close(layer)
                            plan.remove(pair)
                        }
                    }
                }
            }
        }
        Line(Modifier.fillMaxWidth()) {
            Icon("arrow-up-down", size = rem(.875f), tint = C.mutedText)
            Select(plan.space(pair).ifEmpty { tr("ワークスペース") }, tag = "calendar-space:$id", tip = tr("ワークスペース"), icon = "folder", small = true, enabled = !plan.busy) { at ->
                m.layers.menu(at, plan.places.map { one -> Choice(one.text("name"), checked = one.text("id") == pair.space) { plan.put(pair, pair.copy(space = one.text("id"))) } })
            }
        }
    }
}
