package app.malakt.mobile

import android.Manifest.permission.READ_CALENDAR
import android.Manifest.permission.WRITE_CALENDAR
import android.content.ContentProviderOperation
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.CalendarContract.Instances
import android.provider.CalendarContract.Reminders
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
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

private const val EVERYWHERE = "all"
private const val UNFILED = "unfiled"
private const val GOOGLE = "com.google"
private const val OWN = "malakt-mahoz"
private const val OWN_COLOR = 0xff487ab1.toInt()

private class Shelf(val id: String, val name: String, val writable: Boolean, val account: String, val type: String, val color: Int) {
    val source get() = if (type == GOOGLE) "Google" else account.takeIf { it != OWN }.orEmpty()
}

internal data class CalendarPair(val calendar: String, val spaces: List<String>, val into: String)

private fun pairOf(saved: JSONObject): CalendarPair {
    val one = saved.text("space")
    return CalendarPair(
        saved.text("calendar"),
        if (saved.has("spaces")) saved.strings("spaces") else listOf(one).filter { it.isNotEmpty() },
        saved.text("into").ifEmpty { one.ifEmpty { UNFILED } },
    )
}

private fun calendars(resolver: ContentResolver): List<Shelf> {
    val made = mutableListOf<Shelf>()
    checkNotNull(resolver.query(
        Calendars.CONTENT_URI, arrayOf(Calendars._ID, Calendars.CALENDAR_DISPLAY_NAME, Calendars.CALENDAR_ACCESS_LEVEL, Calendars.ACCOUNT_NAME, Calendars.ACCOUNT_TYPE, Calendars.CALENDAR_COLOR),
        "${Calendars.CALENDAR_ACCESS_LEVEL}>=?", arrayOf(Calendars.CAL_ACCESS_READ.toString()), null,
    )) { tr("同期できませんでした") }.use { rows -> while (rows.moveToNext()) made += Shelf(rows.getString(0), rows.getString(1).orEmpty(), rows.getInt(2) >= Calendars.CAL_ACCESS_CONTRIBUTOR, rows.getString(3).orEmpty(), rows.getString(4).orEmpty(), rows.getInt(5)) }
    return made
}

private fun newCalendar(resolver: ContentResolver): String {
    val uri = Calendars.CONTENT_URI.buildUpon().appendQueryParameter(CalendarContract.CALLER_IS_SYNCADAPTER, "true")
        .appendQueryParameter(Calendars.ACCOUNT_NAME, OWN).appendQueryParameter(Calendars.ACCOUNT_TYPE, CalendarContract.ACCOUNT_TYPE_LOCAL).build()
    val values = ContentValues().apply {
        put(Calendars.ACCOUNT_NAME, OWN)
        put(Calendars.ACCOUNT_TYPE, CalendarContract.ACCOUNT_TYPE_LOCAL)
        put(Calendars.OWNER_ACCOUNT, OWN)
        put(Calendars.NAME, OWN)
        put(Calendars.CALENDAR_DISPLAY_NAME, OWN)
        put(Calendars.CALENDAR_COLOR, OWN_COLOR)
        put(Calendars.CALENDAR_ACCESS_LEVEL, Calendars.CAL_ACCESS_OWNER)
        put(Calendars.CALENDAR_TIME_ZONE, whole.id)
        put(Calendars.VISIBLE, 1)
        put(Calendars.SYNC_EVENTS, 1)
    }
    return resolver.insert(uri, values)?.lastPathSegment ?: error(tr("専用のカレンダーを作れませんでした"))
}

private fun round(key: String): Pair<Long, String>? = key.split('.').takeIf { it.size == 3 && it[0] == "occurrence" }?.let { (it[1].toLongOrNull() ?: return null) to it[2] }

private fun ContentResolver.column(from: Uri, name: String, where: String, vararg args: String): List<String> =
    checkNotNull(query(from, arrayOf(name), where, args, null)) { tr("同期できませんでした") }.use { rows -> buildList { while (rows.moveToNext()) add(rows.getString(0)) } }

private fun canceled(resolver: ContentResolver, key: String): Boolean {
    val (at, series) = round(key) ?: return false
    return resolver.column(Events.CONTENT_URI, Events._ID, "original_id=? AND originalInstanceTime=? AND eventStatus=?", series, "$at", "${Events.STATUS_CANCELED}").isNotEmpty()
}

private fun alive(resolver: ContentResolver, calendar: String, key: String) =
    resolver.column(Events.CONTENT_URI, Events._ID, "calendar_id=? AND deleted=0 AND _id=?", calendar, round(key)?.second ?: key).isNotEmpty() && !canceled(resolver, key)

private fun kept(resolver: ContentResolver, key: String) =
    resolver.column(Events.CONTENT_URI, Events._ID, "deleted=0 AND _id=?", round(key)?.second ?: key).isNotEmpty() && !canceled(resolver, key)

private fun removeEvent(resolver: ContentResolver, calendar: String, id: String): Boolean {
    val part = round(id)
    val own = if (part == null) id else resolver.column(Events.CONTENT_URI, Events._ID, "calendar_id=? AND deleted=0 AND original_id=? AND originalInstanceTime=?", calendar, part.second, "${part.first}").firstOrNull()
    val gone = ContentValues().apply { put(Events.STATUS, Events.STATUS_CANCELED) }
    if (part == null) resolver.delete(Uri.withAppendedPath(Events.CONTENT_URI, id), null, null)
    else if (own != null) resolver.update(Uri.withAppendedPath(Events.CONTENT_URI, own), gone, null, null)
    else {
        if (!named(resolver, part.second)) return false
        gone.put(Events.ORIGINAL_INSTANCE_TIME, part.first)
        resolver.insert(Events.CONTENT_EXCEPTION_URI.buildUpon().appendPath(part.second).build(), gone) ?: return false
    }
    return true
}

private class Seen(val key: String, val event: String, val series: String?, val start: Long, val item: JSONObject)

private fun read(resolver: ContentResolver, from: Uri, single: Boolean, where: String, calendar: String): List<Seen> {
    val columns = if (single) arrayOf(Events._ID, Events.TITLE, Events.DESCRIPTION, Events.DTSTART, Events.ALL_DAY, Events.DTEND)
    else arrayOf(Instances.EVENT_ID, Events.TITLE, Events.DESCRIPTION, Instances.BEGIN, Events.ALL_DAY, Instances.END, Events.ORIGINAL_ID, Events.ORIGINAL_INSTANCE_TIME)
    val made = mutableListOf<Seen>()
    checkNotNull(resolver.query(from, columns, "calendar_id=? AND $where", arrayOf(calendar), "${columns[3]} ASC")) { tr("同期できませんでした") }.use { rows ->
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

private const val SETTLE = 1_500L

private fun allowed(context: Context) = arrayOf(READ_CALENDAR, WRITE_CALENDAR).all { context.checkSelfPermission(it) == PERMISSION_GRANTED }

class Agenda(private val m: Mobile, private val context: Context) {
    private val turn = Mutex()
    private var waiting: Job? = null
    private var told = ""
    private var observer: ContentObserver? = null

    init {
        val saved = context.getSharedPreferences("calendar", 0)
        saved.edit().apply { saved.all.keys.filter { it.startsWith("held.") }.forEach { remove(it) } }.apply()
    }

    fun close() {
        observer?.let(context.contentResolver::unregisterContentObserver)
        observer = null
    }

    fun soon() {
        waiting?.cancel()
        waiting = m.scope.launch {
            delay(SETTLE)
            m.scope.launch { pass() }
        }
    }

    suspend fun take(block: suspend () -> Unit) = turn.withLock { block() }

    private suspend fun pass() {
        if (m.locked || !allowed(context)) return
        try {
            var changed = 0
            take {
                val plan = CalendarPlan(m, context)
                if (!plan.synced) return@take
                watch()
                changed = plan.follow()
            }
            told = ""
            if (changed > 0 && !m.locked) m.load()
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            if (told == failure.message.orEmpty()) return
            told = failure.message.orEmpty()
            m.fail(failure, tr("同期できませんでした"))
        }
    }

    private fun watch() {
        if (observer != null) return
        observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) = soon()
        }.also { context.contentResolver.registerContentObserver(CalendarContract.CONTENT_URI, true, it) }
    }
}

private class CalendarPlan(private val m: Mobile, context: Context) {
    private val resolver = context.contentResolver
    private val links = context.getSharedPreferences("calendar", 0)
    private val shelf = context.getSharedPreferences("agenda", 0)
    private val profile = m.profile
    var pairs by mutableStateOf(shelf.getString(profile, null)?.let { json("pairs" to JSONArray(it)).rows("pairs") }.orEmpty().map(::pairOf))
        private set
    var calendars by mutableStateOf(emptyList<Shelf>())
        private set
    var places by mutableStateOf(emptyList<JSONObject>())
        private set
    var busy by mutableStateOf(false)
        private set
    var fault by mutableStateOf("")
        private set

    val ready get() = pairs.any { it.spaces.isNotEmpty() }
    fun calendar(pair: CalendarPair) = calendars.firstOrNull { it.id == pair.calendar }

    private fun held(calendar: String) = "held.$profile.$calendar"
    private fun armed(calendar: String) = "armed.$profile.$calendar"
    private val own get() = "own.$profile"
    private val due get() = pairs.filter { it.spaces.isNotEmpty() && !links.contains(held(it.calendar)) }
    val synced get() = due.isNotEmpty()
    fun checked(pair: CalendarPair, place: JSONObject) = pair.spaces.any { it == EVERYWHERE || it == place.text("id") || it in place.strings("within") }

    fun spaces(pair: CalendarPair): String {
        if (EVERYWHERE in pair.spaces) return tr("すべて")
        val chosen = places.filter { checked(pair, it) }
        return if (chosen.size > 1) tr("{n} 件", "n" to chosen.size) else chosen.firstOrNull()?.text("name") ?: tr("ワークスペース")
    }

    fun into(pair: CalendarPair) = (places.firstOrNull { it.text("id") == pair.into } ?: places.firstOrNull { it.text("id") == UNFILED })?.text("name").orEmpty()

    private fun keep(next: List<CalendarPair>) {
        pairs = next
        shelf.edit().putString(profile, JSONArray(next.map { json("calendar" to it.calendar, "spaces" to JSONArray(it.spaces), "into" to it.into) }).toString()).apply()
    }

    private fun ties(calendar: String) = "$profile.$calendar.".let { prefix ->
        links.all.filterKeys { it.startsWith(prefix) }.entries.associate { it.key.removePrefix(prefix) to it.value.toString() }
    }

    private suspend fun look() {
        places = m.send(native("agenda_places"), profile).rows("places")
        calendars = offMain { calendars(resolver) }
    }

    fun start() = run { look() }

    fun refuse() { fault = tr("カレンダーへのアクセスを許可してください") }

    fun add() = run {
        look()
        m.agenda.take {
            val place = offMain { dedicated(true) } ?: return@take
            calendars = offMain { calendars(resolver) }
            links.edit().putBoolean(held(place.id), true).remove(armed(place.id)).apply()
            keep(listOf(CalendarPair(place.id, listOf(EVERYWHERE), UNFILED)))
        }
    }

    private fun dedicated(create: Boolean): Shelf? {
        val all = calendars(resolver)
        val saved = shelf.getString(own, null)
        all.firstOrNull { it.id == saved && (it.name == OWN || it.account == OWN) }?.let { return it }
        all.firstOrNull { it.name == OWN && it.writable }?.let {
            use(it.id)
            return it
        }
        if (!create) return null
        val made = newCalendar(resolver)
        links.edit().apply { for (key in ties(made).keys) remove("$profile.$made.$key") }.apply()
        use(made)
        return calendars(resolver).first { it.id == made }
    }

    private fun use(calendar: String) {
        shelf.edit().putString(own, calendar).apply()
        links.edit().remove(armed(calendar)).apply()
    }

    private suspend fun settled(asked: Boolean): Shelf? {
        if (pairs.isEmpty()) return null
        val place = offMain { dedicated(asked || !shelf.contains(own)) } ?: return null
        calendars = offMain { calendars(resolver) }
        val old = pairs.filter { it.calendar != place.id }
        if (old.isEmpty()) return place
        val spaces = pairs.flatMap { it.spaces }.distinct()
        links.edit().apply {
            for (pair in old) for (key in ties(pair.calendar).keys) remove("$profile.${pair.calendar}.$key")
            if (pairs.all { links.contains(held(it.calendar)) }) putBoolean(held(place.id), true)
            remove(armed(place.id))
        }.apply()
        keep(listOf(CalendarPair(place.id, if (EVERYWHERE in spaces) listOf(EVERYWHERE) else spaces, pairs.first().into)))
        return place
    }

    fun put(pair: CalendarPair, next: CalendarPair) {
        if (next.spaces.isEmpty()) links.edit().remove(armed(next.calendar)).apply()
        keep(pairs.map { if (it == pair) next else it })
    }

    fun toggle(pair: CalendarPair, place: String) = run {
        val made = m.send(native("agenda_toggle", "chosen" to JSONArray(pair.spaces), "place" to place), profile)
        put(pair, pair.copy(spaces = made.strings("chosen")))
    }

    fun remove(pair: CalendarPair) {
        if (busy) return
        keep(pairs - pair)
        fault = ""
    }

    fun sync() = run {
        look()
        try {
            m.agenda.take {
                val place = settled(true) ?: return@take
                for (pair in pairs) {
                    val calendar = calendar(pair)?.takeIf { it.id == place.id } ?: continue
                    if (pair.spaces.isEmpty()) continue
                    sync(pair, calendar)
                }
            }
        } finally { m.run { m.load() } }
    }

    fun unhold() {
        links.edit().apply { for (pair in pairs) remove(held(pair.calendar)) }.apply()
        m.agenda.soon()
    }

    suspend fun follow(): Int {
        calendars = offMain { calendars(resolver) }
        var changed = 0
        if (settled(false) == null) return 0
        for (pair in due) {
            val calendar = calendar(pair) ?: continue
            if (m.locked || m.profile != profile) break
            val made = sync(pair, calendar)
            changed += made.getInt("added") + made.getInt("updated") + made.getInt("removed")
        }
        return changed
    }

    private suspend fun sync(pair: CalendarPair, calendar: Shelf): JSONObject = offMain {
        val known = ties(pair.calendar)
        val found = events(resolver, pair.calendar, known.keys)
        val claims = pairs.filter { it.calendar != pair.calendar && calendar(it)?.writable == true }.map { JSONArray(it.spaces) }
        val elsewhere = pairs.filter { it.calendar != pair.calendar }.flatMap { other ->
            ties(other.calendar).filterKeys { alive(resolver, other.calendar, it) }.values
        }
        val made = m.send(
            native(
                "agenda", "kind" to "event", "workspaces" to JSONArray(pair.spaces), "into" to pair.into, "others" to JSONArray(claims), "writable" to calendar.writable, "items" to found,
                "links" to json(*known.toList().toTypedArray()), "elsewhere" to elsewhere,
                "gone" to JSONArray(known.keys.filter { key -> found.none { it.text("id") == key } && !kept(resolver, key) }),
                "fresh" to !links.contains(armed(pair.calendar)),
            ),
            profile,
        )
        val prefix = "$profile.${pair.calendar}."
        links.edit().apply {
            for ((key, link) in made.map("links")) putString(prefix + key, link)
            for (key in made.strings("dropped")) remove(prefix + key)
        }.apply()
        for (id in made.strings("removes")) {
            if (removeEvent(resolver, pair.calendar, id)) links.edit().remove(prefix + id).apply()
        }
        val before = found.associateBy { it.text("id") }
        val latest = if (made.rows("writes").any { it.text("id").isNotEmpty() }) events(resolver, pair.calendar, known.keys).associateBy { it.text("id") } else emptyMap()
        for (write in made.rows("writes")) {
            val id = write.text("id")
            if (id.isNotEmpty() && !alive(resolver, pair.calendar, id)) continue
            val old = before[id]
            val new = latest[id]
            if (old != null && new != null && listOf("title", "description", "start", "due").any { old.text(it) != new.text(it) }) continue
            val rings = write.getJSONArray("alarms").let { all -> List(all.length(), all::getInt) }
            val written = writeEvent(resolver, pair.calendar, write.obj("entry"), id, rings)
            if (written.isNotEmpty()) links.edit().putString(prefix + written, write.text("link")).apply()
        }
        links.edit().putBoolean(armed(pair.calendar), true).apply()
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
    val ask = rememberLauncherForActivityResult(RequestMultiplePermissions()) { given -> if (given.values.all { it }) plan.add() else plan.refuse() }
    val again = rememberLauncherForActivityResult(RequestMultiplePermissions()) { given -> if (given.values.all { it }) plan.sync() else plan.refuse() }
    LaunchedEffect(plan) { if (plan.pairs.isNotEmpty() && allowed(context)) plan.start() }
    DisposableEffect(plan) { onDispose { plan.unhold() } }
    Stack(Modifier.fillMaxWidth().testTag("calendar"), s(3)) {
        for (pair in plan.pairs) key(pair.calendar) { Tie(m, plan, pair) }
        Wrap {
            if (plan.pairs.isNotEmpty()) Btn(tr("同期する"), "refresh-cw", size = Big.S, tag = "calendar-sync", enabled = plan.ready, busy = plan.busy) { if (allowed(context)) plan.sync() else again.launch(needs) }
            else Btn(tr("連携", "button"), "calendar-sync", fill = Fill.Framed, size = Big.S, tag = "calendar-start", enabled = !plan.busy) {
                if (allowed(context)) plan.add() else ask.launch(needs)
            }
        }
        if (plan.fault.isNotEmpty()) Txt(plan.fault, Modifier.testTag("fault"), Size.XS, C.danger)
    }
}

@Composable
private fun Tie(m: Mobile, plan: CalendarPlan, pair: CalendarPair) {
    val id = pair.calendar
    val place = plan.calendar(pair)
    fun pick(what: Picking) {
        val at = plan.pairs.indexOfFirst { it.calendar == id }
        if (at >= 0) m.layers.sheet(fit = true) { layer -> CalendarPick(plan, what, at) { m.layers.close(layer) } }
    }
    Stack(Modifier.fillMaxWidth().framedBox(glass(C.popover)).padding(s(3)), s(2)) {
        Line(Modifier.fillMaxWidth()) {
            place?.let { Box(Modifier.size(s(2.5f)).clip(RoundedCornerShape(50)).background(Color(it.color))) }
            Txt(OWN, Modifier.testTag("calendar-list:$id"), lines = 1)
            Quiet(place?.source.orEmpty(), Modifier.weight(1f), Size.SM, lines = 1)
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.XS, tip = tr("連携を外す"), tag = "calendar-remove:$id", enabled = !plan.busy) {
                m.layers.dialog(tr("連携を外す")) { layer ->
                    Quiet(tr("「{name}」の連携を外していいですか？タスクと予定は残ります。", "name" to OWN), size = Size.SM)
                    Foot {
                        Btn(tr("キャンセル"), fill = Fill.Ghost) { m.layers.close(layer) }
                        Btn(tr("外す"), fill = Fill.Danger, tag = "confirm") {
                            m.layers.close(layer)
                            plan.remove(pair)
                        }
                    }
                }
            }
        }
        Choose(tr("ワークスペース"), plan.spaces(pair), "layers", "calendar-space:$id", !plan.busy) { pick(Picking.Spaces) }
        Choose(tr("追加先"), plan.into(pair), "inbox", "calendar-into:$id", !plan.busy) { pick(Picking.Into) }
    }
}

@Composable
private fun Choose(label: String, value: String, icon: String, tag: String, enabled: Boolean, open: () -> Unit) =
    Apart(s(2), { Quiet(label, size = Size.SM) }) {
        Select(value, tag = tag, tip = label, icon = icon, small = true, enabled = enabled) { open() }
    }

@Composable
private fun Apart(gap: Dp, lead: @Composable () -> Unit, tail: @Composable () -> Unit) =
    Layout({ Box { lead() }; Box { tail() } }, Modifier.fillMaxWidth()) { items, limits ->
        val wide = limits.maxWidth
        val inside = Constraints(maxWidth = wide)
        val beside = items[0].maxIntrinsicWidth(limits.maxHeight) + gap.roundToPx() + items[1].maxIntrinsicWidth(limits.maxHeight) <= wide
        val (first, second) = items.map { it.measure(inside) }
        if (beside) {
            val high = maxOf(first.height, second.height)
            layout(wide, high) {
                first.place(0, (high - first.height) / 2)
                second.place(wide - second.width, (high - second.height) / 2)
            }
        } else {
            val below = first.height + gap.roundToPx() / 2
            layout(wide, below + second.height) {
                first.place(0, 0)
                second.place(wide - second.width, below)
            }
        }
    }

private enum class Picking { Spaces, Into }

@Composable
private fun ColumnScope.CalendarPick(plan: CalendarPlan, what: Picking, at: Int, close: () -> Unit) {
    Line(Modifier.fillMaxWidth().padding(horizontal = s(4))) {
        val title = when (what) {
            Picking.Spaces -> tr("ワークスペース")
            Picking.Into -> tr("追加先")
        }
        Txt(title, Modifier.weight(1f).heads(), Size.LG, lines = 1)
        Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("閉じる"), tag = "dialog-close") { close() }
    }
    val pair = plan.pairs.getOrNull(at) ?: return
    Stack(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = s(4)).padding(bottom = s(6)), s(2)) {
        when (what) {
            Picking.Spaces -> {
                Block { Check("pick:$EVERYWHERE", tr("すべて"), "layers", EVERYWHERE in pair.spaces, !plan.busy) { plan.toggle(pair, EVERYWHERE) } }
                Block {
                    for (place in plan.places) {
                        val to = place.text("id")
                        Check("pick:$to", place.text("name"), mark(to), plan.checked(pair, place), !plan.busy) { plan.toggle(pair, to) }
                    }
                }
            }
            Picking.Into -> Block {
                for (place in plan.places) {
                    val to = place.text("id")
                    val on = to == pair.into
                    Pick("pick:$to", place.text("name"), on, true, { Icon(mark(to), size = rem(1f), tint = C.mutedText) }, {
                        if (on) Icon("check", size = rem(1f), tint = C.primary)
                    }) {
                        plan.put(pair, pair.copy(into = to))
                        close()
                    }
                }
            }
        }
    }
}

private fun mark(place: String) = if (place == UNFILED) "inbox" else "folder"

@Composable
private fun Block(content: @Composable ColumnScope.() -> Unit) =
    Column(Modifier.fillMaxWidth().framedBox(glass(C.popover)).padding(vertical = s(1)), content = content)

@Composable
private fun Check(tag: String, label: String, icon: String, on: Boolean, enabled: Boolean, run: () -> Unit) =
    Pick(tag, label, on, enabled, { Icon(icon, size = rem(1f), tint = C.mutedText) }, {
        Icon(if (on) "square-check" else "square", size = rem(1.25f), tint = if (on) C.primary else C.mutedText)
    }, run)

@Composable
private fun Pick(tag: String, label: String, on: Boolean, enabled: Boolean, lead: @Composable () -> Unit, tail: @Composable () -> Unit, run: () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = TOUCH).press(tag, label, enabled, active = C.pressed, run = run).semantics { selected = on }.padding(horizontal = s(3)),
    Arrangement.spacedBy(s(2.5f)), Alignment.CenterVertically,
) {
    lead()
    Txt(label, Modifier.weight(1f), color = if (enabled) ink() else C.mutedText, lines = 1)
    tail()
}
