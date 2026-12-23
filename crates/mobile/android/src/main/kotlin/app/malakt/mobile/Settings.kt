package app.malakt.mobile

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.webkit.CookieManager
import android.webkit.WebStorage
import android.webkit.WebView
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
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
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import kotlinx.coroutines.flow.takeWhile
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject

val CONTROL get() = u(220)
private val PAGES_WIDE get() = u(760)
private const val SETTLE = 3_000L
private val unnamed = setOf("themes", "layouts", "people", "keys", "plugins")
private val roomed = setOf(
    "Scene", "Clear", "Blur", "Font", "MonoFont", "Accent", "Light", "Dark", "TextZoom", "Density", "Feel", "Cards", "Float", "AppNameShown", "AppName", "AppIcon",
    "TaskStatus", "TaskPriority", "TaskAssignee", "TaskDue", "TaskWorkspace", "TaskRemember", "TaskAllDone", "DueFormat", "TimeBasis", "StatsPeriod", "StatsWeek",
    "WorkspaceFirst", "WorkspaceAiIcon", "WorkspaceSettings", "AlertHour", "DoneRoles", "DonePeople", "DoneWorkspaces",
)
private val broad = setOf(
    "bots", "service", "custom", "server", "model", "agent", "rule", "routine", "schedule", "catch", "caught",
    "keyless", "http", "devices", "calendar", "caldav", "area", "pattern",
)
private val gathered = setOf("AlertTimed", "AlertDate")
private val folded = setOf("DoneWhen", "AutoLock", "LockedNotices", "AiShell", "AiUsageShell", "AiAgentShell", "AiCoordinator")
private val fromPc = setOf("custom", "plan", "key")
private val apple = setOf("reminders")

fun Mobile.settings(section: String = "", about: String = "") {
    val access = Access()
    layers.dialog("設定", u(860), tall = true, bare = true) { layer ->
        CompositionLocalProvider(LocalAccess provides access) { SettingsFrame(this@settings, section, about) { layers.close(layer) } }
    }
}

private class Slot(val key: String, val page: Int, val show: @Composable () -> Unit)

@Composable
private fun ColumnScope.SettingsFrame(m: Mobile, section: String, about: String, close: () -> Unit) {
    var find by remember { mutableStateOf("") }
    val all = view(m, screen("settings", "q" to "")) ?: return
    val shown = view(m, screen("settings", "q" to find.trim())) ?: return
    val seat = remember { Seat(m) }
    KnowMind(m, m.mindKey())
    val scroll = rememberLazyListState()
    val caught = view(m, screen("caught"))?.rows("rows").orEmpty().isNotEmpty()
    val pages = m.pagesOf(shown, seat, caught)
    val slots = slots(m, seat, pages, about, close)
    val page by remember(slots) { derivedStateOf { slots.getOrNull(if (scroll.canScrollForward) scroll.firstVisibleItemIndex else slots.lastIndex)?.page ?: 0 } }
    var aimed by remember { mutableStateOf(section) }
    val jump = { page: String -> aimed = page }
    val dragged by scroll.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(slots.size, aimed) {
        val at = slots.indexOfFirst { it.key == "page:$aimed" || it.key == "section:$aimed" || it.key == "card:$aimed" }
        if (at < 0) return@LaunchedEffect
        scroll.scrollToItem(at)
        withTimeoutOrNull(SETTLE) {
            snapshotFlow { dragged to (scroll.firstVisibleItemIndex != at && scroll.canScrollForward) }.takeWhile { !it.first }.collect { if (it.second) scroll.scrollToItem(at) }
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
                    val hit = pages.any { it.text("id") == id }
                    val on = pages.getOrNull(page)?.text("id") == id
                    if (wide) NavLink(row.text("name"), row.text("icon"), on, modifier = Modifier.alpha(if (hit) 1f else .4f), tag = "page-nav:$id") { jump(id) }
                    else Box(
                        Modifier.alpha(if (hit) 1f else .4f).size(u(36))
                            .press("page-nav:$id", row.text("name"), hit, if (on) C.accent else Color.Transparent, C.accent, Round.md) { jump(id) },
                        contentAlignment = Alignment.Center,
                    ) { Icon(row.text("icon"), size = u(14), tint = if (on) C.accentText else C.foreground) }
                }
            }
            Column(Modifier.weight(1f).fillMaxHeight().leftLine()) {
                Entry(find, { find = it }, Modifier.fillMaxWidth().padding(start = s(5), end = s(4), bottom = s(4)), "設定を検索", icon = "search", clear = true)
                LazyColumn(Modifier.weight(1f).imePadding().fadingBar(scroll).testTag("settings"), scroll, PaddingValues(start = s(5), end = s(4), bottom = s(4))) {
                    if (slots.isEmpty()) item { Quiet("見つかりません。", Modifier.padding(horizontal = s(1)), Size.SM) }
                    put(slots)
                }
            }
        }
    }
}

private fun LazyListScope.put(slots: List<Slot>) {
    for (slot in slots) item(slot.key) { slot.show() }
}

private fun Mobile.fits(row: JSONObject, served: Served, caught: Boolean): Boolean {
    val kind = served.kind
    if (mirrored && row.text("look") in fromPc) return true
    return when (row.text("look")) {
        "lock_now" -> lockEnabled
        "caught" -> caught
        "custom" -> kind == "custom"
        "server" -> kind == "local"
        "plan" -> kind == "plan"
        "key" -> kind in setOf("api", "custom", "local")
        "agent" -> kind in agents
        "effort" -> served.row.optBoolean("effort") || listed(served.own)?.efforts.orEmpty().isNotEmpty()
        "coordinator" -> kind !in agents
        in apple -> false
        else -> when (row.text("id")) {
            "AutoLock", "LockedNotices" -> lockEnabled
            "BootAlerts" -> hasAlerts
            "Resident" -> prefs.getBoolean("background.$profile", false)
            else -> true
        }
    }
}

private fun Mobile.pagesOf(shown: JSONObject, seat: Seat, caught: Boolean): List<JSONObject> {
    val served = seat.served()
    stamp
    return shown.rows("pages").mapNotNull { page ->
        val sections = page.rows("sections").mapNotNull { section ->
            section.rows("rows").filter { fits(it, served, caught) }.takeIf { it.isNotEmpty() }?.let { section.with("rows" to it) }
        }
        if (sections.isEmpty()) null else page.with("sections" to sections)
    }
}

private fun slots(m: Mobile, seat: Seat, pages: List<JSONObject>, about: String, close: () -> Unit, titled: Boolean = true): List<Slot> = buildList {
    pages.forEachIndexed { index, page ->
        val sections = page.rows("sections")
        if (titled) add(Slot("page:${page.text("id")}", index) {
            Txt(page.text("name"), Modifier.padding(start = s(1), end = s(1), bottom = s(4)), Size.XL)
        })
        for (section in sections) {
            val name = section.text("name")
            val id = section.text("id")
            if (sections.size > 1 || name != page.text("name")) add(Slot("section:$id", index) {
                Row(Modifier.padding(horizontal = s(1)).padding(bottom = s(3)), Arrangement.spacedBy(s(2)), Alignment.CenterVertically) {
                    Icon(section.text("icon"), size = rem(.875f), tint = C.mutedText)
                    Quiet(name, size = Size.BASE, lines = 1)
                }
            })
            add(Slot("card:$id", index) {
                Column(Modifier.fillMaxWidth().padding(bottom = s(8)).panel(glass(C.popover), C.border.copy(alpha = C.border.alpha * .6f), Round.lg).padding(horizontal = s(4))) {
                    section.rows("rows").forEachIndexed { at, row -> key(row.text("id")) { SettingRow(m, seat, row, at == 0, about, close) } }
                }
            })
        }
    }
}

@Composable
fun SettingsPanel(m: Mobile, page: String, seat: Seat, modifier: Modifier = Modifier) {
    val shown = view(m, screen("settings", "q" to "")) ?: return
    val scroll = rememberLazyListState()
    val caught = view(m, screen("caught"))?.rows("rows").orEmpty().isNotEmpty()
    val pages = m.pagesOf(shown, seat, caught).filter { it.text("id") == page }
    val slots = slots(m, seat, pages, "", {}, false)
    LazyColumn(modifier.fillMaxWidth().clearOfKeys().fadingBar(scroll).testTag("settings"), scroll, PaddingValues(s(3))) {
        put(slots)
        foot()
    }
}

@Composable
private fun SettingRow(m: Mobile, seat: Seat, row: JSONObject, first: Boolean, about: String, close: () -> Unit) {
    val look = row.text("look")
    val id = row.text("id")
    val line = if (first) Modifier else Modifier.topLine(C.border.copy(alpha = C.border.alpha * .6f))
    val inset = if (row.optBoolean("nested")) Modifier.padding(start = s(6)) else Modifier
    val label: @Composable () -> Unit = {
        Column(verticalArrangement = Arrangement.spacedBy(s(.5f))) {
            Txt(row.text("name"))
            if (row.text("note").isNotEmpty()) Quiet(row.text("note"))
        }
    }
    val control: @Composable () -> Unit = { Control(m, seat, row, about, close) }
    Box(Modifier.fillMaxWidth().then(inset).then(line).padding(vertical = if (look in unnamed || look == "http") s(3) else s(4)).testTag("setting:$id")) {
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
    val put = row.obj("put")
    act("put", "kind" to put.text("kind"), "id" to put.text("id"), "key" to row.text("field").ifEmpty { row.text("id") }, "value" to value, then = then)
}

@Composable
fun Reset(run: () -> Unit) = Btn(icon = "rotate-ccw", fill = Fill.Ghost, size = Big.S, tip = "標準に戻す", run = run)

@Composable
fun Plain(
    label: String, icon: String = "", modifier: Modifier = Modifier, tag: String = label, tip: String = "", enabled: Boolean = true, wide: Boolean = false,
    more: Boolean = false, soft: Boolean = false, tall: Boolean = false, wraps: Boolean = false, open: (Rect) -> Unit,
) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        modifier.alpha(if (enabled) 1f else .5f).keep { bounds = it }.then(if (wide) Modifier.fillMaxWidth() else Modifier)
            .heightIn(min = s(if (tall) 8 else 6)).press(tag, tip, enabled, C.background, C.pressed, Round.md) { open(bounds) }
            .edge(1.dp, C.input, RoundedCornerShape(Round.md)).padding(horizontal = if (tall) s(2.5f) else s(2), vertical = if (wraps) s(.5f) else 0.dp),
        Arrangement.spacedBy(if (soft || tall) s(2) else s(1), if (wide && !more) Alignment.CenterHorizontally else Alignment.Start), Alignment.CenterVertically,
    ) {
        if (icon.isNotEmpty()) Icon(icon, size = rem(if (tall) 1f else .875f), tint = if (soft) C.mutedText else C.foreground)
        Txt(label, Modifier.weight(1f, fill = wide && more), lines = if (wraps) Int.MAX_VALUE else 1, leading = 1.25f)
        if (more) Icon("chevron-down", size = rem(if (soft) .875f else .75f), tint = if (soft) C.mutedText else C.foreground)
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
        if (back != null) Reset { back() } else if (id in roomed) Spacer(Modifier.size(s(6)))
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
        "shell" -> Kept(reset) { ShellSetting(m, row, Modifier.weight(1f, false).widthIn(max = CONTROL)) }
        "app_icon" -> Kept(reset) {
            Opener(row.text("text"), "", "app-icon", Modifier.weight(1f, false).widthIn(max = CONTROL), { AppFace(value, row.text("tint")) }) { m.pickAppIcon(row) }
        }
        "font" -> Kept(reset) { Opener(row.text("text"), "", "font:$id", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickFont(row) } }
        "scene" -> Kept(reset) { Opener(row.text("text"), "", "scene", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickScene(row) } }
        "themes" -> Themes(m, row)
        "layouts" -> Layouts(m, row)
        "menu" -> Kept(reset) {
            Select(row.text("text"), Modifier.weight(1f, false).widthIn(max = CONTROL), "menu:$id", row.text("name"), row.text("icon"), true) { m.setMenu(it, row.rows("menu")) {} }
        }
        "place" -> Kept(reset) { Opener(row.text("text"), "", "place", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickPlace(row) } }
        "workspace" -> Kept(reset) { Opener(row.text("text"), "", "workspace", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickSpace(row.text("name")) } }
        "except" -> Kept(reset) { Opener(row.text("text"), "", "except:$id", Modifier.weight(1f, false).widthIn(max = CONTROL)) { m.pickExcept(id) } }
        "open" -> Plain("開く", when (id) { "NewWindow" -> "app-window"; "Pomodoro" -> "timer"; else -> "alarm-clock" }, tag = "open:$id") {
            close()
            when (id) {
                "NewWindow" -> m.addWindow()
                "Pomodoro" -> m.window.go(Place("pomodoro"))
                else -> m.window.go(Place("timer"))
            }
        }
        "shortcuts" -> Plain("開く", "keyboard", tag = "open:$id") { m.keys() }
        "restore" -> Held("resume.${m.profile}", row) { m.resume(it) }
        "background" -> BackgroundSetting(m, row)
        "resident" -> Resident(m, row)
        "boot_alerts" -> Held("restart.${m.profile}", row) { m.prefs.edit().putBoolean("restart.${m.profile}", it).apply() }
        "alerts" -> AlertSetting(m, row)
        "update" -> UpdateSetting(m, row)
        "folder" -> FolderSetting(m)
        "pattern" -> PatternSetting(m, row)
        "erase" -> EraseSetting(m)
        "wipe" -> WipeSetting(m, row)
        "export" -> ExportSetting(m)
        "import" -> ImportSetting(m)
        "lock" -> LockSetting(m)
        "lock_now" -> Plain("ロック", "lock", tag = "lock-now") { m.lock() }
        "service", "custom", "server", "plan", "key", "agent", "model", "effort", "coordinator" -> AiSetting(m, seat, row)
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
private fun Zoom(m: Mobile, row: JSONObject, reset: @Composable () -> Unit) {
    val choices = row.rows("choices")
    val zoom = row.text("value").toIntOrNull() ?: 100
    val at = choices.firstOrNull { it.optInt("id") == zoom }
    val less = choices.lastOrNull { it.optInt("id") < zoom }
    val more = choices.firstOrNull { it.optInt("id") > zoom }
    val step = { next: JSONObject? -> if (next != null) m.put(row, next.text("id")) }
    Kept(reset) {
        Btn(icon = "minus", size = Big.S, tip = "縮小", enabled = less != null) { step(less) }
        Txt(at?.text("name") ?: "${row.text("value")}%", Modifier.widthIn(min = u(52)), mono = true, lines = 1, align = androidx.compose.ui.text.style.TextAlign.Center)
        Btn(icon = "plus", size = Big.S, tip = "拡大", enabled = more != null) { step(more) }
    }
}

@Composable
private fun TextSetting(m: Mobile, row: JSONObject, modifier: Modifier) {
    val value = row.text("value")
    var text by remember(value) { mutableStateOf(value) }
    val hint = when (row.text("id")) {
        "AppName" -> "Malakt Mahoz"
        "AiServer" -> "http://"
        else -> row.text("hint").ifEmpty { "sh -lc" }
    }
    val save = { if (text != value) m.put(row, text.trim()) }
    Entry(text, { text = it }, modifier.widthIn(max = CONTROL).fillMaxWidth(), hint, row.text("name"), "text:${row.text("id")}", leave = save, done = save)
}

@Composable
private fun AreaSetting(m: Mobile, row: JSONObject) {
    val value = row.text("value")
    var text by remember(value) { mutableStateOf(value) }
    val save = { if (text != value) m.put(row, text) }
    val blur = LocalFocusManager.current
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1)), Alignment.Bottom) {
        Entry(text, { text = it }, Modifier.weight(1f).height(u(72)), row.text("hint"), row.text("name"), "area:${row.text("id")}", lines = 2, leave = save)
        Btn(icon = "check", fill = Fill.Ghost, size = Big.S, tip = "保存", tag = "area-save:${row.text("id")}") {
            save()
            blur.clearFocus()
        }
    }
}

@Composable
private fun Held(key: String, row: JSONObject, change: (Boolean) -> Unit) {
    val prefs = LocalContext.current.getSharedPreferences("profiles", 0)
    var on by remember(key) { mutableStateOf(prefs.getBoolean(key, false)) }
    OnOff(on, row.text("name"), "switch:${row.text("id")}") {
        on = it
        change(it)
    }
}

@Composable
private fun BackgroundSetting(m: Mobile, row: JSONObject) {
    val context = LocalContext.current
    val target = m.profile
    var on by remember(target) { mutableStateOf(m.prefs.getBoolean("background.$target", false)) }
    var checking by remember { mutableStateOf(false) }
    var runs by remember(target) { mutableStateOf(BackgroundWork.history(context, target)) }
    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(s(1))) {
        Line(gap = s(1)) {
            if (on && !m.lockEnabled) Btn(icon = "play", fill = Fill.Ghost, size = Big.S, tip = "今すぐ実行", tag = "background-now", busy = checking) {
                checking = true
                m.scope.launch {
                    try {
                        BackgroundWork.perform(m.getApplication(), true)
                        runs = BackgroundWork.history(context, target)
                        m.load()
                    } finally { checking = false }
                }
            }
            OnOff(on, row.text("name"), "switch:${row.text("id")}") {
                on = it
                m.prefs.edit().putBoolean("background.$target", it).apply()
                if (!BackgroundWork.schedule(context)) m.fail("バックグラウンドの実行を予約できませんでした")
                m.refresh()
            }
        }
        if (on && m.lockEnabled) Quiet("ロックの設定中は休止")
        else if (on) {
            for (run in runs) Line(Modifier.testTag("ran:${run.name}"), s(1)) {
                Icon(if (run.ok) "circle-check" else "circle-x", size = s(3), tint = if (run.ok) C.success else C.danger)
                Quiet("${run.name} ${run.time} ${if (run.ok) "成功" else "失敗"}", lines = 1)
            }
        }
    }
}

@Composable
private fun Resident(m: Mobile, row: JSONObject) {
    val context = LocalContext.current
    OnOff(BackgroundWork.active, row.text("name"), "switch:${row.text("id")}") {
        if (BackgroundWork.active) BackgroundWork.stop(context)
        else runCatching { context.startForegroundService(Intent(context, ActiveWork::class.java)) }.onFailure { m.fail("常駐を始められませんでした") }
    }
}

@Composable
private fun AlertSetting(m: Mobile, row: JSONObject) {
    val context = LocalContext.current
    val ask = rememberLauncherForActivityResult(RequestPermission()) { if (it) m.schedule(true) else m.fail("通知が許可されていません") }
    OnOff(m.hasAlerts, row.text("name"), "switch:${row.text("id")}") { on ->
        val need = Build.VERSION.SDK_INT >= 33 && context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        if (on && need) ask.launch(Manifest.permission.POST_NOTIFICATIONS) else m.schedule(on)
    }
}

@Composable
private fun UpdateSetting(m: Mobile, row: JSONObject) {
    val jobs = m.base.obj("jobs")
    var busy by remember { mutableStateOf(false) }
    Line(gap = s(1)) {
        Quiet(jobs.text("version"), Modifier.testTag("app-version"), lines = 1)
        Btn(icon = "external-link", fill = Fill.Ghost, size = Big.S, tip = "配布ページを開く", tag = "releases") { m.browse(jobs.text("releases")) }
        Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = "今すぐ確認", tag = "update-now", busy = busy) {
            busy = true
            m.run {
                try {
                    val done = m.send(native("job", "command" to "release", "values" to JSONObject()))
                    val url = done.rows("rows").firstOrNull()?.text("url").orEmpty().ifEmpty { jobs.text("releases") }
                    if (done.optBoolean("changed") || done.rows("rows").isNotEmpty()) m.browse(url)
                    m.say(done.text("message"))
                } finally { busy = false }
            }
        }
        OnOff(jobs.optBoolean("refresh"), row.text("name"), "switch:${row.text("id")}") { on ->
            m.run {
                m.send(native("job", "command" to "release_auto", "values" to json("enabled" to on.toString())))
                m.load()
            }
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
        Plain(kept.ifEmpty { null }?.let { Uri.parse(it).lastPathSegment?.substringAfterLast(':') } ?: "毎回選ぶ", "folder", Modifier.weight(1f, false), "download-folder", "保存先") { pick.launch(null) }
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
    Plain("消す", tag = "browser-erase") {
        m.layers.confirm("ブラウザのデータを消す", "アプリ内ブラウザのログインの情報とキャッシュを消します。元に戻せません。", "消す") {
            WebStorage.getInstance().deleteAllData()
            WebView(context).apply {
                clearCache(true)
                clearHistory()
                clearFormData()
                destroy()
            }
            CookieManager.getInstance().apply { removeAllCookies { flush() } }
            m.say("ブラウザのデータを消しました")
        }
    }
}

@Composable
private fun WipeSetting(m: Mobile, row: JSONObject) = Line(gap = s(2)) {
    Quiet(row.text("text"), size = Size.SM, lines = 1)
    Plain("消す", tag = "wipe:${row.text("id")}") {
        m.layers.confirm("PC のブラウザのデータを消す", "PC のアプリ内ブラウザのログインの情報とキャッシュを消します。元に戻せません。", "消す") {
            m.put(row, "") { m.say("ブラウザのデータを消しました") }
        }
    }
}

@Composable
private fun ExportSetting(m: Mobile) {
    val pick = rememberLauncherForActivityResult(CreateDocument("application/zip")) { if (it != null) m.export(it, native("export")) }
    Plain("エクスポート", tag = "export") { pick.launch("malakt-mahoz-${LocalDate.now()}.zip") }
}

@Composable
private fun ImportSetting(m: Mobile) {
    val pick = rememberLauncherForActivityResult(OpenDocument()) { if (it != null) m.import(it) }
    Plain("インポート", tag = "import") { pick.launch(arrayOf("*/*")) }
}

@Composable
private fun LockSetting(m: Mobile) {
    val activity = LocalContext.current as Main
    Wrap(gap = s(1), end = true) {
        Chip("なし", !m.lockEnabled, tag = "lock:off") { if (m.lockEnabled) activity.authenticate(false) }
        Chip("パスキー", m.lockEnabled, tag = "lock:on") { if (!m.lockEnabled) activity.authenticate(true) }
    }
}
