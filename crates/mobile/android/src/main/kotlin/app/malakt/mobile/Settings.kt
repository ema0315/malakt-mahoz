package app.malakt.mobile

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.webkit.WebView
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.AnimationVector1D
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.takeWhile
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject

val CONTROL get() = u(220)
private val PAGES_WIDE get() = u(760)
private const val SETTLE = 3_000L
private val unnamed = setOf("themes", "layouts", "people", "keys", "plugins", "language", "bots")
private val pictured = setOf("themes", "layouts")
private val roomed = setOf(
    "Scene", "Clear", "Blur", "Font", "MonoFont", "Accent", "Light", "Dark", "TextZoom", "ButtonSize", "Density", "Feel", "Cards", "Float", "AppNameShown", "AppName", "AppIcon",
    "TaskStatus", "TaskPriority", "TaskAssignee", "TaskDue", "TaskWorkspace", "TaskRemember", "TaskAllDone", "DueFormat", "TimeBasis", "StatsPeriod", "StatsWeek",
    "WorkspaceFirst", "WorkspaceAiIcon", "WorkspaceSettings", "AlertHour", "DoneRoles", "DonePeople", "DoneWorkspaces",
)
private val broad = setOf(
    "bots", "service", "custom", "server", "model", "rule", "routine", "schedule", "catch", "caught",
    "keyless", "http", "devices", "calendar", "caldav", "area", "pattern", "autonomy",
)
private val gathered = setOf("AlertTimed", "AlertDate")
private val folded = setOf("DoneWhen", "AutoLock", "LockedNotices", "AiShell", "AiAcpShell", "AiUsageShell", "AiAgentShell", "AiCoordinator")
private val unfolding = setOf("bots", "rule", "routine", "schedule", "catch")
private val fromPc = setOf("custom", "server", "plan", "key")
private val apple = setOf("reminders")

fun Mobile.settings(section: String = "", about: String = "", fitting: String = "") {
    this.fitting = fitting
    val access = Access()
    val unsent = mutableStateMapOf<String, String>()
    layers.dialog(tr("設定"), u(860), tall = true, bare = true) { layer ->
        CompositionLocalProvider(LocalAccess provides access, LocalUnsent provides unsent) { SettingsFrame(this@settings, section, about) { layers.close(layer) } }
    }
}

@Composable
fun ServiceSetup(m: Mobile, id: String) {
    val seat = remember { Seat(m) { id } }
    DisposableEffect(m) {
        onDispose {
            m.fitting = ""
            m.chooseSetUp()
        }
    }
    KnowMind(m, m.fitKey(id))
    val shown = view(m, screen("settings", "q" to "")) ?: return
    val asked = m.fitted(shown, seat, null).flatMap { it.groups }.flatMap { it.rows }.filter { it.text("look") in fromPc }
    val unsent = remember { mutableStateMapOf<String, String>() }
    CompositionLocalProvider(LocalUnsent provides unsent) {
        Column {
            asked.forEachIndexed { at, row -> key(row.text("id")) { SettingRow(m, seat, row, at == 0, false, "") {} } }
        }
    }
}

fun Mobile.settingsSection(id: String, title: String) {
    val access = Access()
    val unsent = mutableStateMapOf<String, String>()
    layers.dialog(title) { layer ->
        CompositionLocalProvider(LocalAccess provides access, LocalUnsent provides unsent) { SectionSettings(this@settingsSection, id) { layers.close(layer) } }
    }
}

@Composable
private fun SectionSettings(m: Mobile, id: String, close: () -> Unit) {
    val seat = remember { Seat(m) }
    val shown = view(m, screen("settings", "q" to "")) ?: return
    val rows = m.fitted(shown, seat, null).flatMap { it.groups }.filter { it.id == id }.flatMap { it.rows }
    Column {
        rows.forEachIndexed { at, row -> key(row.text("id")) { SettingRow(m, seat, row, at == 0, false, "", close) } }
    }
}

private data class Group(val id: String, val name: String, val icon: String, val rows: List<JSONObject>)
private data class Page(val id: String, val name: String, val groups: List<Group>)
private class Slot(val key: String, val page: Int, val show: @Composable () -> Unit)

@Composable
private fun ColumnScope.SettingsFrame(m: Mobile, section: String, about: String, close: () -> Unit) {
    var find by remember { mutableStateOf("") }
    var uncaught by remember { mutableStateOf(false) }
    val told = view(m, screen("settings", "q" to ""))
    val caught = view(m, screen("caught")) { uncaught = true }
    val sought = if (find.isBlank()) null else view(m, screen("settings", "q" to find.trim()))
    val seat = remember { Seat(m) { m.fitting } }
    DisposableEffect(m) { onDispose { m.chooseSetUp() } }
    KnowMind(m, m.mindKey())
    if (m.fitting.isNotEmpty()) KnowMind(m, m.fitKey(m.fitting))
    val all = told ?: return
    if (caught == null && !uncaught) return
    val pages = m.fitted(sought ?: all, seat, caught)
    val arrange = arranged(all)
    var opened by remember { mutableStateOf(setOf<String>()) }
    val folding = arrange == "fold" && find.isBlank()
    val slots = remember(pages, about, arrange, folding, opened) {
        slots(m, seat, pages, about, close, folding = folding, compact = arrange == "columns", opened = opened) { opened = if (it in opened) opened - it else opened + it }
    }
    val scroll = rememberLazyListState(slots.placeOf(section).coerceAtLeast(0))
    val page by remember(slots) { derivedStateOf { slots.getOrNull(if (scroll.canScrollForward) scroll.firstVisibleItemIndex else slots.lastIndex)?.page ?: 0 } }
    var aimed by remember { mutableStateOf(section) }
    val jump = { page: String -> aimed = page }
    val dragged by scroll.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(slots.size, aimed) {
        val at = slots.placeOf(aimed)
        if (at < 0) return@LaunchedEffect
        if (scroll.firstVisibleItemIndex != at || scroll.firstVisibleItemScrollOffset != 0) scroll.scrollToItem(at)
        withTimeoutOrNull(SETTLE) {
            snapshotFlow { dragged to (scroll.firstVisibleItemIndex != at && scroll.canScrollForward) }.takeWhile { !it.first }.collect { if (it.second) withContext(Dispatchers.Main) { scroll.scrollToItem(at) } }
        }
        aimed = ""
    }
    BoxWithConstraints(Modifier.weight(1f)) {
        val wide = maxWidth >= PAGES_WIDE
        Row(Modifier.fillMaxSize()) {
            val rail = rememberScrollState()
            Column(
                (if (wide) Modifier.width(u(180)) else Modifier).fillMaxHeight().verticalScroll(rail).padding(start = s(4), end = s(2)),
                Arrangement.spacedBy(s(1)),
            ) {
                all.rows("pages").forEachIndexed { index, row ->
                    val id = row.text("id")
                    val hit = pages.any { it.id == id }
                    val on = pages.getOrNull(page)?.id == id
                    if (wide) NavLink(row.text("name"), row.text("icon"), on, modifier = Modifier.alpha(if (hit) 1f else .4f), tag = "page-nav:$id") { jump(id) }
                    else Box(
                        Modifier.alpha(if (hit) 1f else .4f).size(u(36)).semantics { selected = on }
                            .press("page-nav:$id", row.text("name"), hit, if (on) C.accent else Color.Transparent, C.accent, Round.md) { jump(id) },
                        contentAlignment = Alignment.Center,
                    ) { Icon(row.text("icon"), size = u(14), tint = if (on) C.accentText else C.foreground) }
                }
            }
            Column(Modifier.weight(1f).fillMaxHeight().leftLine()) {
                Entry(find, { find = it }, Modifier.fillMaxWidth().padding(start = s(5), end = s(4), bottom = s(4)), tr("設定を検索"), icon = "search", clear = true)
                LazyColumn(Modifier.weight(1f).imePadding().fadingBar(scroll).testTag("settings"), scroll, PaddingValues(start = s(5), end = s(4), bottom = s(4))) {
                    if (slots.isEmpty()) item { Quiet(tr("見つかりません。"), Modifier.padding(horizontal = s(1)), Size.SM) }
                    put(slots)
                }
            }
        }
    }
}

private class Drift {
    private var motion: Animatable<Int, AnimationVector1D>? = null

    fun toward(scope: CoroutineScope, goal: Int): Int {
        val now = motion ?: Animatable(goal, Int.VectorConverter).also { motion = it }
        if (now.targetValue != goal) scope.launch { now.animateTo(goal, tween(Look.span(200), easing = Quint)) }
        return now.value
    }
}

@Composable
private fun rememberDrift(): Drift {
    val wide = LocalConfiguration.current.screenWidthDp
    return remember(Look.rem, Look.rows, wide) { Drift() }
}

@Composable
private fun Modifier.stretching(): Modifier {
    val scope = rememberCoroutineScope()
    val drift = rememberDrift()
    return clipToBounds().layout { item, limits ->
        val placed = item.measure(limits)
        layout(placed.width, drift.toward(scope, placed.height)) { placed.place(0, 0) }
    }
}

@Composable
private fun Modifier.sliding(): Modifier {
    val scope = rememberCoroutineScope()
    val drift = rememberDrift()
    var goal by remember { mutableStateOf<Int?>(null) }
    return onPlaced { goal = it.positionInParent().y.roundToInt() }.offset { IntOffset(0, goal?.let { drift.toward(scope, it) - it } ?: 0) }
}

private fun List<Slot>.placeOf(place: String) = indexOfFirst { it.key == "page:$place" || it.key == "section:$place" || it.key == "card:$place" }

@Composable
private fun Mobile.fitted(shown: JSONObject, seat: Seat, caught: JSONObject?): List<Page> {
    val any = caught?.rows("rows").orEmpty().isNotEmpty()
    return remember(this, shown, seat, any) { derivedStateOf { pagesOf(shown, seat, any) } }.value
}

private fun LazyListScope.put(slots: List<Slot>) {
    for (slot in slots) item(slot.key) { slot.show() }
}

private fun Mobile.fits(row: JSONObject, served: Served, caught: Boolean): Boolean {
    val kind = served.kind
    if (mirrored && row.text("look") in fromPc) return true
    return when (row.text("look")) {
        "lock_now" -> lockEnabled
        "language" -> Words.languages.isNotEmpty()
        "caught" -> caught
        "custom" -> kind == "custom"
        "server" -> kind == "local"
        "plan" -> kind == "plan"
        "key" -> kind in setOf("api", "custom", "local")
        "effort" -> tuned(served) != null
        "coordinator" -> kind != "agent"
        in apple -> false
        else -> when (row.text("id")) {
            "AutoLock", "LockedNotices" -> lockEnabled
            "AiBrowserLinks", "AiSlackBrowser" -> mirrored
            else -> true
        }
    }
}

private fun spoken(row: JSONObject): JSONObject {
    if (row.text("look") == "buttons") return row.with(
        "look" to "chips", "value" to "${Buttons.chosen}", "choices" to Buttons.choices, "standard" to "${Buttons.STANDARD}", "changed" to (Buttons.chosen != Buttons.STANDARD),
    )
    if (row.text("look") != "language") return row
    val system = json("id" to "", "name" to tr("システムに合わせる"))
    return row.with("value" to Words.chosen, "choices" to listOf(system) + Words.languages)
}

private fun Mobile.pagesOf(shown: JSONObject, seat: Seat, caught: Boolean): List<Page> {
    val served = seat.served()
    stamp
    return shown.rows("pages").mapNotNull { page ->
        val groups = page.rows("sections").mapNotNull { section ->
            section.rows("rows").mapNotNull { seated(it, served) }.filter { fits(it, served, caught) }.map(::spoken).takeIf { it.isNotEmpty() }
                ?.let { Group(section.text("id"), section.text("name"), section.text("icon"), it) }
        }
        if (groups.isEmpty()) null else Page(page.text("id"), page.text("name"), groups)
    }
}

private fun arranged(all: JSONObject) = all.rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }
    .firstOrNull { it.text("id") == "SettingsArrange" }?.text("value") ?: "columns"

private fun slots(
    m: Mobile, seat: Seat, pages: List<Page>, about: String, close: () -> Unit, titled: Boolean = true,
    folding: Boolean = false, compact: Boolean = false, opened: Set<String> = emptySet(), unfold: (String) -> Unit = {},
): List<Slot> = buildList {
    pages.forEachIndexed { index, page ->
        if (titled) add(Slot("page:${page.id}", index) {
            Txt(page.name, Modifier.padding(start = s(1), end = s(1), bottom = s(4)).heads(), Size.LG)
        })
        for ((id, name, icon, rows) in page.groups) {
            if (page.groups.size > 1 || name != page.name) add(Slot("section:$id", index) {
                Row(Modifier.padding(horizontal = s(1)).padding(bottom = s(3)), Arrangement.spacedBy(s(2)), Alignment.CenterVertically) {
                    Icon(icon, size = rem(.875f), tint = C.mutedText)
                    Quiet(name, Modifier.heads(), Size.BASE, lines = 1)
                }
            })
            val unfolds = rows.any { it.text("look") in unfolding }
            val more = if (folding) rows.filter { it.optBoolean("folds") } else emptyList()
            val usual = if (folding) rows.filterNot { it.optBoolean("folds") } else rows
            add(Slot("card:$id", index) {
                Column(Modifier.fillMaxWidth().padding(bottom = s(8)).panel(glass(C.popover), C.border.copy(alpha = C.border.alpha * .6f), Round.lg).then(if (unfolds) Modifier else Modifier.stretching()).padding(horizontal = s(4))) {
                    val line: @Composable (JSONObject, Boolean) -> Unit = { row, first -> key(row.text("id")) { Box(if (unfolds) Modifier else Modifier.sliding()) { SettingRow(m, seat, row, first, compact, about, close) } } }
                    usual.forEachIndexed { at, row -> line(row, at == 0) }
                    if (more.isNotEmpty()) {
                        val open = id in opened
                        More(more.joinToString(tr("・")) { it.text("name") }, open, usual.isEmpty(), "more:$id") { unfold(id) }
                        if (open) for (row in more) line(row, false)
                    }
                }
            })
        }
    }
}

@Composable
fun SettingsPanel(m: Mobile, page: String, seat: Seat, modifier: Modifier = Modifier, about: String = "") {
    val shown = view(m, screen("settings", "q" to "")) ?: return
    val scroll = rememberLazyListState()
    val caught = view(m, screen("caught"))
    val pages = m.fitted(shown, seat, caught)
    val arrange = arranged(shown)
    var opened by remember { mutableStateOf(setOf<String>()) }
    val slots = remember(pages, page, about, arrange, opened) {
        slots(m, seat, pages.filter { it.id == page }, about, {}, false, arrange == "fold", arrange == "columns", opened) { opened = if (it in opened) opened - it else opened + it }
    }
    val unsent = remember { mutableStateMapOf<String, String>() }
    CompositionLocalProvider(LocalUnsent provides unsent) {
        LazyColumn(modifier.fillMaxWidth().clearOfKeys().fadingBar(scroll).testTag("settings"), scroll, PaddingValues(s(3))) {
            put(slots)
            foot()
        }
    }
}

@Composable
private fun More(names: String, open: Boolean, first: Boolean, tag: String, run: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().then(if (first) Modifier else Modifier.topLine(C.border.copy(alpha = C.border.alpha * .6f)))
            .heightIn(min = TOUCH).press(tag, tr("詳細"), true, Color.Transparent, C.accent, Round.md, run = run),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Icon(if (open) "chevron-down" else "chevron-right", size = rem(.875f))
        Txt(tr("詳細"))
        Quiet(names, Modifier.weight(1f), lines = 1)
    }
}

@Composable
private fun SettingRow(m: Mobile, seat: Seat, row: JSONObject, first: Boolean, compact: Boolean, about: String, close: () -> Unit) {
    val look = row.text("look")
    val id = row.text("id")
    val line = if (first) Modifier else Modifier.topLine(C.border.copy(alpha = C.border.alpha * .6f))
    val inset = if (row.optBoolean("nested")) Modifier.padding(start = s(6)) else Modifier
    val gap = if (compact) s(2) else if (look in unnamed || look == "http") s(3) else s(4)
    var noted by remember { mutableStateOf(false) }
    val label: @Composable () -> Unit = {
        Column(verticalArrangement = Arrangement.spacedBy(s(.5f))) {
            val note = row.text("note")
            if (compact && note.isNotEmpty()) {
                Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.CenterVertically) {
                    Txt(row.text("name"), Modifier.weight(1f, false))
                    Btn(icon = "info", fill = Fill.Ghost, size = Big.XS, tip = tr("説明"), tag = "note:$id") { noted = !noted }
                }
                if (noted) Quiet(note)
            } else {
                Txt(row.text("name"))
                if (note.isNotEmpty()) Quiet(note)
            }
        }
    }
    val control: @Composable () -> Unit = { Control(m, seat, row, about, close) }
    Box(Modifier.fillMaxWidth().then(inset).then(line).padding(top = if (look in pictured) 0.dp else gap, bottom = gap).testTag("setting:$id")) {
        when {
            look in unnamed -> control()
            look == "http" -> HttpSetting(m, label)
            look == "devices" -> Devices(m, label)
            look == "pcs" -> Pcs(m, label)
            id in gathered -> Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2))) {
                Row(Modifier.heightIn(min = s(6)), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) { label() }
                    if (row.optBoolean("changed")) Reset { m.put(row, row.text("standard")) }
                }
                control()
            }
            look in broad || id == "AlertHour" -> Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(3))) {
                label()
                control()
            }
            else -> Split(Modifier.fillMaxWidth(), label, control, look == "chips" && id !in folded || look == "effort", look == "effort")
        }
    }
}

@Composable
fun Split(modifier: Modifier = Modifier, label: @Composable () -> Unit, control: @Composable () -> Unit, wraps: Boolean = false, start: Boolean = false, below: Dp = s(2)) =
    Layout({ Box { label() }; Box { control() } }, modifier) { items, limits ->
        val wide = limits.maxWidth
        val gap = s(4).roundToPx()
        val right = items[1].measure(Constraints(maxWidth = wide))
        val roomy = wide >= PAGES_WIDE.roundToPx() / 2
        val whole = if (wraps) items[1].maxIntrinsicWidth(Constraints.Infinity) else right.width
        val beside = items[0].maxIntrinsicWidth(Constraints.Infinity) + gap + whole <= wide || (roomy && wide - gap - right.width >= u(160).roundToPx())
        val left = items[0].measure(Constraints(maxWidth = if (beside) wide - gap - right.width else wide))
        if (beside) {
            val high = maxOf(left.height, right.height)
            layout(wide, high) {
                left.place(0, (high - left.height) / 2)
                right.place(wide - right.width, (high - right.height) / 2)
            }
        } else {
            val top = left.height + below.roundToPx()
            layout(wide, top + right.height) {
                left.place(0, 0)
                right.place(if (start) 0 else wide - right.width, top)
            }
        }
    }

private fun Mobile.backOf(row: JSONObject): (() -> Unit)? {
    val choices = row.rows("choices")
    return when (row.text("id")) {
        "Scene" -> if (row.text("value").isEmpty()) null else ({ put(row, "") })
        "DoneRoles" -> if (row.text("value").split(',').filter { it.isNotEmpty() }.size == choices.size) null else ({ put(row, choices.joinToString(",") { it.text("id") }) })
        "DonePeople", "DoneWorkspaces" -> {
            val act = if (row.text("id") == "DonePeople") "except_person" else "except_workspace"
            choices.filter { !it.optBoolean("on") }.takeIf { it.isNotEmpty() }?.let { off -> { for (one in off) act(act, "id" to one.text("id")) } }
        }
        else -> if (row.optBoolean("changed")) ({ put(row, row.text("standard")) }) else null
    }
}

fun Mobile.put(row: JSONObject, value: Any?, then: (JSONObject) -> Unit = {}) {
    if (row.text("id") == "Language") return speak(value as? String ?: "")
    if (row.text("id") == "ButtonSize") return resize((value as? String)?.toIntOrNull() ?: Buttons.STANDARD)
    val put = row.obj("put")
    act("put", "kind" to put.text("kind"), "id" to put.text("id"), "key" to row.text("field").ifEmpty { row.text("id") }, "value" to value) { done ->
        if ("/" in put.text("id")) askMind(put.text("id"))
        if (put.text("id").startsWith(fitKey(""))) askMind(mindKey())
        then(done)
    }
}

@Composable
fun Reset(run: () -> Unit) = Btn(icon = "rotate-ccw", fill = Fill.Ghost, size = Big.S, tip = tr("標準に戻す"), run = run)

@Composable
fun Plain(
    label: String, icon: String = "", modifier: Modifier = Modifier, tag: String = label, tip: String = "", enabled: Boolean = true, wide: Boolean = false,
    more: Boolean = false, soft: Boolean = false, tall: Boolean = false, wraps: Boolean = false, busy: Boolean = false, mark: Badged? = null, open: (Rect) -> Unit,
) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        modifier.alpha(if (enabled) 1f else .5f).keep { bounds = it }.then(if (wide) Modifier.fillMaxWidth() else Modifier)
            .heightIn(min = s(if (tall) 8 else 6)).press(tag, tip, enabled, C.background, C.pressed, Round.md) { open(bounds) }
            .edge(1.dp, C.input, RoundedCornerShape(Round.md)).padding(horizontal = if (tall) s(2.5f) else s(2), vertical = if (wraps) s(.5f) else 0.dp),
        Arrangement.spacedBy(if (soft || tall) s(2) else s(1), if (wide && !more) Alignment.CenterHorizontally else Alignment.Start), Alignment.CenterVertically,
    ) {
        if (icon.isNotEmpty()) Icon(icon, size = rem(if (tall) 1f else .875f), tint = if (soft) C.mutedText else C.foreground)
        Line(Modifier.weight(1f, fill = wide && more), s(1)) {
            Txt(label, Modifier.weight(1f, fill = false), lines = if (wraps) Int.MAX_VALUE else 1, leading = 1.25f)
            if (mark != null) Mark(mark)
        }
        if (busy) Spinner(rem(.75f)) else if (more) Icon("chevron-down", size = rem(if (soft) .875f else .75f), tint = if (soft) C.mutedText else C.foreground)
    }
}

@Composable
fun Central(label: String, modifier: Modifier = Modifier, tag: String = label, tip: String = "", open: (Rect) -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        modifier.keep { bounds = it }.heightIn(min = s(8)).press(tag, tip, true, C.background, C.pressed, Round.md) { open(bounds) }
            .edge(1.dp, C.input, RoundedCornerShape(Round.md)).padding(horizontal = s(2.5f)),
        Arrangement.spacedBy(s(2), Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        Txt(label, Modifier.weight(1f, false), lines = 1, leading = 1.25f)
        Icon("chevron-down", size = rem(.875f), tint = C.mutedText)
    }
}

@Composable
internal fun AppFace(icon: String, color: String, size: Dp = u(22)) {
    if (icon.isEmpty()) Image(painterResource(R.drawable.icon), null, Modifier.size(size))
    else if (icon.startsWith("custom")) Icon(icon, size = size, round = false)
    else Box(Modifier.size(size).clip(RoundedCornerShape(size * .22f)).background(tint(color, Navy)), contentAlignment = Alignment.Center) {
        Icon(icon, size = size * .6f, tint = Color.White)
    }
}

@Composable
private fun Kept(reset: @Composable () -> Unit, control: @Composable RowScope.() -> Unit) = Line(gap = s(1)) {
    control()
    reset()
}

@Composable
private fun Control(m: Mobile, seat: Seat, row: JSONObject, about: String, close: () -> Unit) {
    val id = row.text("id")
    val value = row.text("value")
    val reset: @Composable () -> Unit = {
        val back = m.backOf(row)
        if (back != null) Reset { back() } else if (id in roomed) Spacer(Modifier.size(TOUCH, if (row.text("look") == "chips" && id !in folded) 0.dp else TOUCH))
    }
    when (row.text("look")) {
        "chips" -> if (id in folded) Kept(reset) {
            val choices = row.rows("choices")
            Central(choices.firstOrNull { it.text("id") == value }?.text("name").orEmpty(), Modifier.weight(1f, false).widthIn(max = CONTROL).fillMaxWidth(), "menu:$id", row.text("name")) { at ->
                m.layers.menu(at, choices.map { choice -> Choice(choice.text("name"), checked = choice.text("id") == value) { m.put(row, choice.text("id")) } })
            }
        } else Picks(m, row, id !in gathered && id != "AlertHour", if (id in gathered) null else reset)
        "switch", "catch_os" -> if (id == "AiCatchOs") CatchOs(m, row) else Kept(reset) { OnOff(value == "true", row.text("name"), "switch:$id") { m.put(row, it) } }
        "slider" -> Kept(reset) {
            val range = if (id == "Clear") 0..70 else 0..100
            Slider(value.toIntOrNull() ?: 0, range, Modifier.weight(1f, false).widthIn(max = CONTROL).fillMaxWidth(), row.text("name")) { m.put(row, it.toString()) }
        }
        "zoom" -> Zoom(m, row, reset)
        "color" -> Kept(reset) { ColorWell(row.text("shown"), row.rows("choices").map { it.text("name") }, row.text("name"), "color:$id") { m.put(row, it) } }
        "text" -> Kept(reset) { TextSetting(m, row, Modifier.weight(1f, false)) }
        "area" -> AreaSetting(m, row)
        "autonomy" -> AutonomySetting(m, row)
        "shell" -> Kept(reset) { ShellSetting(m, row, Modifier.weight(1f, false).widthIn(max = CONTROL)) }
        "app_icon" -> Kept(reset) {
            Opener(row.text("text"), "", "app-icon", Modifier.weight(1f, false).widthIn(max = CONTROL), { AppFace(value, row.text("tint")) }) { m.pickAppIcon(row) }
        }
        "font" -> Kept(reset) { Opener(row.text("text"), "", "font:$id", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickFont(row) } }
        "scene" -> Kept(reset) { Opener(row.text("text"), "", "scene", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickScene(row) } }
        "language" -> Tongues(m, row)
        "themes" -> Themes(m, row)
        "layouts" -> Layouts(m, row)
        "menu" -> Kept(reset) {
            Select(row.text("text"), Modifier.weight(1f, false).widthIn(max = CONTROL), "menu:$id", row.text("name"), row.text("icon"), true) { m.setMenu(it, row.rows("menu")) {} }
        }
        "place" -> Kept(reset) { Opener(row.text("text"), "", "place", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickPlace(row) } }
        "workspace" -> Kept(reset) { Opener(row.text("text"), "", "workspace", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickSpace(row.text("name")) } }
        "except" -> Kept(reset) { Opener(row.text("text"), "", "except:$id", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickExcept(id) } }
        "open" -> Plain(tr("開く"), when (id) { "NewWindow" -> "app-window"; "Pomodoro" -> "timer"; else -> "alarm-clock" }, tag = "open:$id") {
            close()
            when (id) {
                "NewWindow" -> m.addWindow()
                "Pomodoro" -> m.window.go(Place("pomodoro"))
                else -> m.window.go(Place("timer"))
            }
        }
        "shortcuts" -> Plain(tr("開く"), "keyboard", tag = "open:$id") { m.keys() }
        "alerts" -> AlertSetting(m, row)
        "version" -> VersionSetting()
        "update" -> UpdateSetting(m, row)
        "folder" -> FolderSetting(m)
        "pattern" -> PatternSetting(m, row)
        "erase" -> EraseSetting(m)
        "wipe" -> WipeSetting(m, row)
        "export" -> ExportSetting(m)
        "import" -> ImportSetting(m)
        "lock" -> LockSetting(m)
        "lock_now" -> Plain(tr("ロック"), "lock", tag = "lock-now") { m.lock() }
        "service", "custom", "server", "plan", "key", "model", "effort", "coordinator" -> AiSetting(m, seat, row)
        "github", "watch" -> OnlineSetting(m, row)
        "account" -> AccountSetting(m, row)
        "caught" -> Caught(m)
        "bots" -> BotsEditor(m, about)
        "people" -> PeopleEditor(m)
        "rule", "routine", "schedule", "catch" -> Automation(m, row.text("look"), "", true)
        "keys" -> AccessKeys(m)
        "keyless" -> Keyless(m)
        "calendar" -> CalendarSetting(m)
        "caldav" -> CalDav(m)
        "plugins" -> Plugins(m)
    }
}

@Composable
private fun Picks(m: Mobile, row: JSONObject, end: Boolean, reset: (@Composable () -> Unit)?) {
    val id = row.text("id")
    val value = row.text("value")
    val many = row.optBoolean("multi")
    val chosen = if (many) value.split(',').filter { it.isNotEmpty() } else listOf(value)
    Wrap(gap = s(1), end = end) {
        for (choice in row.rows("choices")) {
            val own = choice.text("id")
            Chip(choice.text("name"), own in chosen, tag = "choice:$id:$own", tip = choice.text("tip")) {
                m.put(row, if (!many) own else row.rows("choices").map { it.text("id") }.filter { if (it == own) it !in chosen else it in chosen }.joinToString(","))
            }
        }
        reset?.invoke()
    }
}

@Composable
private fun Tongues(m: Mobile, row: JSONObject) {
    var find by remember { mutableStateOf("") }
    val query = if (Words.grown) find.trim() else ""
    val found = row.rows("choices").filter { it.text("name").contains(query, ignoreCase = true) }
    Column(Modifier.fillMaxWidth()) {
        if (Words.grown) Entry(find, { find = it }, Modifier.fillMaxWidth().padding(bottom = s(2)), tr("検索"), tag = "language-search", icon = "search", clear = true)
        found.forEachIndexed { at, choice ->
            val own = choice.text("id")
            val on = row.text("value") == own
            if (at > 0) Box(Modifier.fillMaxWidth().height(1.dp).background(C.border.copy(alpha = C.border.alpha * .6f)))
            Row(
                Modifier.fillMaxWidth().heightIn(min = TOUCH)
                    .press("choice:Language:$own", choice.text("name"), true, if (on) C.accent else Color.Transparent, C.pressed, Round.md) { m.put(row, own) }
                    .semantics { selected = on }
                    .padding(horizontal = s(2.5f)),
                Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
            ) {
                Txt(choice.text("name"), Modifier.weight(1f), color = if (on) C.accentText else C.foreground)
                if (on) Icon("check", size = rem(1f), tint = C.accentText)
            }
        }
    }
}

@Composable
private fun Zoom(m: Mobile, row: JSONObject, reset: @Composable () -> Unit) {
    val choices = row.rows("choices")
    val zoom = row.text("value").toIntOrNull() ?: 100
    val at = choices.firstOrNull { it.optInt("id") == zoom }
    val less = choices.lastOrNull { it.optInt("id") < zoom }
    val more = choices.firstOrNull { it.optInt("id") > zoom }
    val step = { next: JSONObject? -> if (next != null) m.put(row, next.text("id")) }
    Kept(reset) {
        Btn(icon = "minus", size = Big.S, tip = tr("縮小"), enabled = less != null) { step(less) }
        Txt(at?.text("name") ?: "${row.text("value")}%", Modifier.widthIn(min = u(52)), mono = true, lines = 1, align = androidx.compose.ui.text.style.TextAlign.Center)
        Btn(icon = "plus", size = Big.S, tip = tr("拡大"), enabled = more != null) { step(more) }
    }
}

@Composable
private fun TextSetting(m: Mobile, row: JSONObject, modifier: Modifier) {
    val value = row.text("value")
    var text by remember(value) { mutableStateOf(value) }
    val hint = when (row.text("id")) {
        "AppName" -> "Malakt Mahoz"
        else -> row.text("hint").ifEmpty { "sh -lc" }
    }
    val save = { if (text != value) m.put(row, text.trim()) }
    Entry(text, { text = it }, modifier.widthIn(max = CONTROL).fillMaxWidth(), hint, row.text("name"), "text:${row.text("id")}", leave = save, done = save)
}

@Composable
private fun AutonomySetting(m: Mobile, row: JSONObject) {
    var open by remember { mutableStateOf(false) }
    val rules = JSONObject(row.text("value").ifEmpty { "{}" })
    val levels = rules.rows("levels")
    val commands = rules.rows("commands")
    val change = { kind: String, target: String, level: String -> m.put(row, JSONObject().put(kind, target).put("level", level).toString()) }
    val picks: @Composable (List<JSONObject>, String, String, String) -> Unit = { offered, now, kind, target ->
        Wrap(gap = s(1), end = true) {
            for (level in offered) {
                val own = level.text("id")
                Chip(level.text("name"), now == own, tag = "rule:$target:$own") { change(kind, target, own) }
            }
        }
    }
    Stack(gap = s(2)) {
        Btn(icon = if (open) "chevron-down" else "chevron-right", fill = Fill.Ghost, size = Big.S, tip = row.text("name"), tag = "autonomy") { open = !open }
        if (open) {
            for (command in commands) {
                val prefix = command.text("prefix")
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1)), Alignment.CenterVertically) {
                    Txt(prefix, Modifier.weight(1f))
                    Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("削除"), tag = "rule-remove:$prefix") { change("command", prefix, "standard") }
                }
                picks(levels.filter { it.text("id") != "standard" }, command.text("level"), "command", prefix)
            }
            var text by remember(commands.size) { mutableStateOf("") }
            val add = { if (text.isNotBlank()) change("command", text.trim(), "ask") }
            Entry(text, { text = it }, Modifier.fillMaxWidth(), tr("コマンドの先頭"), tr("コマンドの先頭"), "rule-input", done = add)
            for (operation in rules.rows("operations")) {
                Txt(operation.text("name"))
                picks(levels, operation.text("level"), "operation", operation.text("id"))
            }
        }
    }
}

@Composable
private fun AreaSetting(m: Mobile, row: JSONObject) {
    val value = row.text("value")
    var text by remember(value) { mutableStateOf(value) }
    val save = { if (text != value) m.put(row, text) }
    val blur = LocalFocusManager.current
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1)), Alignment.Bottom) {
        Entry(text, { text = it }, Modifier.weight(1f).height(u(72)), row.text("hint"), row.text("name"), "area:${row.text("id")}", lines = 2, leave = save)
        Btn(icon = "check", fill = Fill.Ghost, size = Big.S, tip = tr("保存"), tag = "area-save:${row.text("id")}") {
            save()
            blur.clearFocus()
        }
    }
}

@Composable
private fun AlertSetting(m: Mobile, row: JSONObject) {
    val context = LocalContext.current
    val ask = rememberLauncherForActivityResult(RequestPermission()) { if (it) m.schedule(true) else m.fail(tr("通知が許可されていません")) }
    OnOff(m.hasAlerts, row.text("name"), "switch:${row.text("id")}") { on ->
        val need = Build.VERSION.SDK_INT >= 33 && context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        if (on && need) ask.launch(Manifest.permission.POST_NOTIFICATIONS) else m.schedule(on)
    }
}

@Composable
private fun VersionSetting() {
    val context = LocalContext.current
    val version = remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty() }
    Quiet(version, Modifier.testTag("app-version"), lines = 1)
}

@Composable
private fun UpdateSetting(m: Mobile, row: JSONObject) {
    OnOff(m.base.obj("jobs").optBoolean("refresh"), row.text("name"), "switch:${row.text("id")}") { on ->
        m.run {
            m.send(native("job", "command" to "release_auto", "values" to json("enabled" to on.toString())))
            m.load()
        }
    }
}

@Composable
private fun FolderSetting(m: Mobile) {
    val context = LocalContext.current
    val key = "downloads.${m.profile}"
    var kept by remember(key) { mutableStateOf(m.prefs.getString(key, "").orEmpty()) }
    val pick = rememberLauncherForActivityResult(OpenDocumentTree()) { uri ->
        if (uri != null) m.attempt {
            context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
            kept = uri.toString()
            m.prefs.edit().putString(key, kept).apply()
        }
    }
    Line(gap = s(1)) {
        Plain(kept.ifEmpty { null }?.let { Uri.parse(it).lastPathSegment?.substringAfterLast(':') } ?: tr("毎回選ぶ"), "folder", Modifier.weight(1f, false), "download-folder", tr("保存先")) { pick.launch(null) }
        if (kept.isNotEmpty()) Reset {
            m.prefs.edit().remove(key).apply()
            kept = ""
        }
    }
}

@Composable
private fun PatternSetting(m: Mobile, row: JSONObject) {
    val value = row.text("value")
    var text by remember(value) { mutableStateOf(value.ifEmpty { "yyyy-mm-dd" }) }
    val on = value.isNotEmpty()
    val save = { if (on && text != value) m.put(row, text.trim()) }
    Stack(gap = s(1)) {
        Wrap {
            OnOff(on, row.text("name"), "switch:${row.text("id")}") { m.put(row, if (it) "yyyy-mm-dd" else "") }
            Entry(text, { text = it }, Modifier.widthIn(max = CONTROL).fillMaxWidth(), "yyyy-mm-dd", row.text("name"), "pattern", enabled = on, leave = save, done = save)
        }
        if (on) Dated(m, text)
    }
}

@Composable
private fun Dated(m: Mobile, text: String) {
    val told = view(m, screen("dated", "text" to text)) ?: return
    val fault = told.text("fault")
    if (fault.isEmpty()) Quiet(told.text("text")) else Txt(fault, size = Size.XS, color = C.danger)
}

@Composable
private fun EraseSetting(m: Mobile) {
    val context = LocalContext.current
    Plain(tr("消す"), tag = "browser-erase") {
        m.layers.confirm(tr("ブラウザのデータを消す"), tr("アプリ内ブラウザのログインの情報とキャッシュを消します。元に戻せません。"), tr("消す")) {
            WebView(context).apply {
                Cookies.attach(this, m.profile)
                clearCache(true)
                clearHistory()
                clearFormData()
                destroy()
            }
            Cookies.erase(m.profile)
        }
    }
}

@Composable
private fun WipeSetting(m: Mobile, row: JSONObject) = Line(gap = s(2)) {
    Quiet(row.text("text"), size = Size.SM, lines = 1)
    Plain(tr("消す"), tag = "wipe:${row.text("id")}") {
        m.layers.confirm(tr("PC のブラウザのデータを消す"), tr("PC のアプリ内ブラウザのログインの情報とキャッシュを消します。元に戻せません。"), tr("消す")) {
            m.put(row, "")
        }
    }
}

@Composable
private fun ExportSetting(m: Mobile) {
    val pick = rememberLauncherForActivityResult(CreateDocument("application/zip")) { if (it != null) m.export(it, native("export")) }
    Plain(tr("エクスポート"), tag = "export") { pick.launch("malakt-mahoz-${LocalDate.now()}.zip") }
}

@Composable
private fun ImportSetting(m: Mobile) {
    val pick = rememberLauncherForActivityResult(OpenDocument()) { if (it != null) m.import(it) }
    Plain(tr("インポート"), tag = "import") { pick.launch(arrayOf("*/*")) }
}

@Composable
private fun LockSetting(m: Mobile) {
    val activity = LocalContext.current as Main
    Wrap(gap = s(1), end = true) {
        Chip(tr("なし"), !m.lockEnabled, tag = "lock:off") { if (m.lockEnabled) activity.authenticate(false) }
        Chip(tr("パスキー"), m.lockEnabled, tag = "lock:on") { if (!m.lockEnabled) activity.authenticate(true) }
    }
}
