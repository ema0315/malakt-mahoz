package app.malakt.mobile

import androidx.activity.compose.BackHandler
import androidx.compose.animation.*
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.max
import org.json.JSONObject

@Composable
fun App(m: Mobile) {
    val context = LocalContext.current
    remember { Look.load(context.assets) }
    val unfollow = remember { Look.follow(context) }
    DisposableEffect(Unit) { onDispose(unfollow) }
    Look.system = LocalDensity.current.fontScale
    val system = isSystemInDarkTheme()
    Look.dark = when (Look.data.text("theme")) {
        "dark" -> true
        "light" -> false
        else -> system
    }
    if (!Look.ready) {
        Box(Modifier.fillMaxSize().background(colorResource(R.color.paper)))
        return
    }
    val activity = context as Main
    LaunchedEffect(m.switching) {
        val on = m.switching ?: return@LaunchedEffect
        m.switching = null
        activity.authenticate(on)
    }
    Host(m.layers) {
        BackHandler(m.layers.open || !m.locked && (m.window.menu || m.window.task.isNotEmpty() || m.window.back.isNotEmpty())) { m.back() }
        Box(Modifier.fillMaxSize().background(C.background)) {
            Backdrop()
            val shut = m.locked || m.pcUnguarded
            if (!shut) AskWhenOnLan(m)
            if (!shut) Column(Modifier.fillMaxSize().testTag("shell")) {
                HeaderBar(m)
                Box(
                    Modifier.weight(1f).fillMaxWidth().clipToBounds()
                        .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)),
                ) { key(m.window.key) { Page(m, m.window) } }
            }
            if (!shut) TutorialCard(m, Modifier.align(Alignment.BottomCenter))
            if (!shut) FeelBar(m, Modifier.align(Alignment.BottomCenter))
            if (!shut) ThreadCover(m)
            AnimatedContent(
                if (shut) m.locked else null, Modifier.fillMaxSize(),
                transitionSpec = { EnterTransition.None togetherWith (if (targetState != null || Look.still) ExitTransition.None else fadeOut(tween(300, easing = Quint))) using null },
                label = "lock",
            ) { locked ->
                if (locked != null) Box(Modifier.fillMaxSize().background(C.background)) {
                    Backdrop()
                    LockScreen(m, locked)
                }
            }
        }
    }
}

fun Mobile.back() {
    if (layers.back() || locked) return
    when {
        window.menu -> window.menu = false
        window.task.isNotEmpty() -> window.task = ""
        else -> window.move(true)
    }
}

@Composable
fun LockScreen(m: Mobile, locked: Boolean) {
    val activity = LocalContext.current as Main
    LifecycleResumeEffect(m.asks) {
        if (m.asks && m.locked && m.lockEnabled) {
            m.asks = false
            activity.authenticate(null)
        }
        onPauseOrDispose {}
    }
    Column(
        Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)),
        Arrangement.spacedBy(s(3), Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        AppMark(Size.LG, bare = locked && m.lockEnabled)
        if (!locked) PcNeedsLock()
        else if (m.lockEnabled) {
            var greeter by remember(m.profile) { mutableStateOf<JSONObject?>(null) }
            LaunchedEffect(m.profile) { greeter = m.greeter() }
            if (greeter?.optBoolean("shows") != false) {
                LockBot(greeter?.optJSONObject("face"))
                val shade = C.foreground.copy(alpha = .1f)
                Box(Modifier.testTag("lock-shadow").size(58.dp, 6.dp).drawBehind { drawOval(shade) })
            }
            Txt(greeting(m.greeting), Modifier.padding(horizontal = s(4)), size = 2f, bold = true, align = TextAlign.Center)
            Btn(tr("ロックを解除して続ける"), "fingerprint-pattern", fill = Fill.Primary, tag = "unlock") { if (m.locked) activity.authenticate(null) }
        } else NeedsLock(m)
        val names = m.profiles.keys().asSequence().toList()
        if (names.size > 1) Btn(m.profiles.text(m.profile), "user", fill = Fill.Ghost, more = true, tag = "profile", modifier = Modifier.widthIn(max = 260.dp), place = {
            m.layers.menu(it, names.map { key -> Choice(m.profiles.text(key), checked = key == m.profile) { m.selectProfile(key) } })
        }) {}
    }
}

private fun greeting(turn: Int): String {
    val all = Words.greetings
    return if (all.isEmpty()) tr("おかえりなさい！") else tr(all[turn % all.size])
}

private val InOut = Easing { if (it < .5f) 2 * it * it else 1 - 2 * (1 - it) * (1 - it) }

@Composable
private fun LockBot(face: JSONObject?) {
    val at = if (Look.still) null else rememberInfiniteTransition(label = "").animateFloat(
        1f, -1f, infiniteRepeatable(tween(1400, easing = InOut), RepeatMode.Reverse), label = "",
    )
    val size = 102.dp
    Box(Modifier.graphicsLayer { translationY = (at?.value ?: 0f) * size.toPx() * .12f }.testTag("lock-bot").size(size), Alignment.Center) {
        if (face == null) return@Box
        if (face.text("icon").isNotEmpty()) Face(face, size)
        else Box(Modifier.size(size).background(C.primary.copy(alpha = .16f), CircleShape), Alignment.Center) {
            Icon("bot", Modifier.graphicsLayer { rotationZ = -6f }, size = size * .5625f, tint = C.primary)
        }
    }
}

@Composable
private fun AppMark(size: Float, bare: Boolean = false) {
    val icon = if (bare) "" else Look.mark.text("appIcon")
    val name = Look.data.text("appName").takeIf { Look.data.optBoolean("appNamed") }.orEmpty()
    if (icon.isEmpty() && name.isEmpty()) return
    Line(Modifier.testTag("app-mark")) {
        if (icon.isNotEmpty()) Icon(icon, Modifier.testTag("app-mark-icon"), size = rem(1.25f), tint = tint(Look.mark.text("appTint"), C.foreground))
        if (name.isNotEmpty()) Txt(name, size = size, lines = 1)
    }
}

class Spot(val title: String, val icon: String = "", val tint: Color? = null, val face: JSONObject? = null)

fun Mobile.space(id: String) = shell.rows("workspaces").firstOrNull { it.text("id") == id }
fun Mobile.bot(id: String) = shell.rows("bots").let { rows -> rows.firstOrNull { it.text("id") == id } ?: rows.firstOrNull { it.optBoolean("main") } }

fun Mobile.spot(window: Window): Spot {
    val place = window.place
    return when (place.kind) {
        "home" -> Spot(tr("ホーム"), "house")
        "list" -> when (place.id) {
            "all" -> Spot(tr("すべてのタスク"), "list-todo")
            "unfiled" -> Spot(tr("未所属のタスク"), "inbox")
            else -> space(place.id)?.let { Spot(it.text("name"), it.text("icon"), tint(it.text("tint"), C.foreground)) } ?: Spot(tr("ワークスペース"), "folder")
        }
        "bot" -> bot(place.id)?.let { Spot(it.text("name"), face = it) } ?: Spot("bot", "bot")
        "artifact" -> Spot(window.title.ifEmpty { tr("アーティファクト") }, "panels-top-left")
        "terminal" -> Spot(tr("ターミナル"), "square-terminal")
        "browser" -> Spot(window.title.ifEmpty { tr("ブラウザ") }, "globe")
        "timer" -> Spot(tr("タイマー"), "alarm-clock")
        "pomodoro" -> Spot(tr("ポモドーロ"), "timer")
        else -> Spot(tr("会話の一覧"), "history")
    }
}

@Composable
private fun SpotIcon(spot: Spot, size: androidx.compose.ui.unit.Dp) {
    if (spot.face != null) Face(spot.face, size, round = false)
    else if (spot.icon.isNotEmpty()) Icon(spot.icon, size = size, tint = spot.tint ?: ink())
}

@Composable
private fun HeaderBar(m: Mobile) {
    val window = m.window
    if (window.place.kind in setOf("terminal", "browser") && window.task.isEmpty()) return
    val spot = m.spot(window)
    TopRow(m) {
        if (spot.face != null) Face(spot.face, u(18)) else if (spot.tint != null) SpotIcon(spot, u(18))
        Txt(spot.title, Modifier.weight(1f).heads().testTag("title"), Size.BASE, bold = true, lines = 1)
    }
    Tabs(m)
}

@Composable
fun TopRow(m: Mobile, terminal: Terminal? = null, page: Browsing? = null, middle: @Composable RowScope.() -> Unit) {
    val window = m.window
    var bounds by remember { mutableStateOf(Rect.Zero) }
    var listed by remember { mutableStateOf(Rect.Zero) }
    if (terminal != null) LaunchedEffect(m.naming) {
        val listing = m.naming.startsWith("group:") || m.naming.startsWith("tab:")
        if (listing) m.layers.popup(listed, Corner.TopRight) { PaneList(m, terminal) }
    }
    Snug {
        Row(
            Modifier.fillMaxWidth().background(glass(C.background)).keep { bounds = it }
                .pointerInput(Unit) { detectTapGestures(onLongPress = { m.headerMenu(bounds) }) }
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))
                .bottomLine().padding(horizontal = 4.dp).height(HEADER),
            Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
        ) {
            Btn(icon = "menu", fill = Fill.Ghost, size = Big.S, tip = tr("メニュー"), on = window.menu) { window.menu = !window.menu }
            Row(Modifier.weight(1f), Arrangement.spacedBy(s(1)), Alignment.CenterVertically, middle)
            if (terminal != null) Box(Modifier.keep { listed = it }) {
                Btn(terminal.panes.size.toString(), fill = Fill.Ghost, size = Big.S, tip = tr("タブの一覧"), tag = "pane-list", place = { at ->
                    m.layers.popup(at, Corner.TopRight) { PaneList(m, terminal) }
                }) {}
            }
            if (window.place.kind == "list" && window.task.isEmpty()) Btn(icon = "chart-column", fill = Fill.Ghost, size = Big.S, tip = tr("統計")) { m.stats(window.place.id) }
            if (m.mirrored) SyncButton(m)
            val busy = m.talks.values.any { it.running } || m.arranging.values.any { it.optBoolean("busy") }
            Box {
                Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.S, tip = tr("操作"), tag = "app-menu", busy = busy, whileBusy = true, place = { at ->
                    m.layers.popup(at, Corner.TopRight) { AppMenu(m, at, page) }
                }) {}
                Count(m.shell.optInt("unread"), Modifier.align(Alignment.TopEnd).offset(5.dp - Big.S.margin, Big.S.margin - 5.dp), small = true)
            }
        }
    }
}

@Composable
private fun PaneList(m: Mobile, terminal: Terminal) {
    val opened = remember { Triple(terminal.index, terminal.split, m.active) }
    val folded = terminal.strip.groups.filter { it.optBoolean("collapsed") }.map { it.optInt("id") }
    val seen = remember { arrayOf<Any>(opened, folded) }
    LaunchedEffect(terminal.index, terminal.split, m.active, folded) {
        val now = Triple(terminal.index, terminal.split, m.active)
        if (seen[1] == folded && seen[0] != now) m.layers.closeMenus()
        seen[0] = now
        seen[1] = folded
    }
    Popover(Modifier.width(u(340)), gap = s(2)) {
        Tabs(m)
        PaneBar(m, terminal)
    }
}

@Composable
private fun AppMenu(m: Mobile, at: Rect, page: Browsing?) {
    val context = LocalContext.current
    val theme = Look.data.text("theme")
    val icons = listOf(Triple("light", tr("ライト"), "sun"), Triple("dark", tr("ダーク"), "moon"), Triple("system", tr("システムに合わせる"), "monitor"))
    val busy = m.talks.values.any { it.running } || m.arranging.values.any { it.optBoolean("busy") }
    fun leave(then: () -> Unit) {
        m.layers.closeMenus()
        then()
    }
    val cells = listOfNotNull<Pair<String, @Composable () -> Unit>>(
        tr("配色") to {
            Btn(icon = icons.first { it.first == theme }.third, fill = Fill.Ghost, size = Big.S, tip = tr("配色")) {
                leave { m.layers.menu(at, icons.map { (id, name, icon) -> Choice(name, icon, theme == id) { m.act("theme", "value" to id) } }, Corner.TopRight) }
            }
        },
        tr("タブを追加") to { Btn(icon = "columns-2", fill = Fill.Ghost, size = Big.S, tip = tr("タブを追加"), run = { leave { m.pickPane() } }) },
        "bots" to { Btn(icon = "bot", fill = Fill.Ghost, size = Big.S, tip = "bots", busy = busy) { leave { m.toggleBot() } } },
        tr("通知") to {
            Box {
                Btn(icon = "bell", fill = Fill.Ghost, size = Big.S, tip = tr("通知")) { leave { m.notices() } }
                Count(m.shell.optInt("unread"), Modifier.align(Alignment.TopEnd).offset(5.dp - Big.S.margin, Big.S.margin - 5.dp), small = true)
            }
        },
        tr("プロファイル") to { Btn(icon = "user", fill = Fill.Ghost, size = Big.S, tip = tr("プロファイル")) { leave { m.profileMenu(at) } } },
        tr("設定") to { Btn(icon = "settings", fill = Fill.Ghost, size = Big.S, tip = tr("設定")) { leave { m.settings() } } },
        if (page != null) tr("その他") to { Btn(icon = "menu", fill = Fill.Ghost, size = Big.S, tip = tr("その他"), tag = "header-more") { leave { m.headerMenu(at) } } } else null,
    )
    Popover(Modifier.width(u(280)), gap = s(2)) {
        if (page != null) Row(Modifier.fillMaxWidth(), Arrangement.SpaceAround, Alignment.CenterVertically) {
            Btn(icon = "arrow-left", fill = Fill.Ghost, size = Big.S, tip = tr("戻る"), tag = "browser-back", enabled = page.back) { page.step(-1) }
            Btn(icon = "arrow-right", fill = Fill.Ghost, size = Big.S, tip = tr("進む"), tag = "browser-forward", enabled = page.forward) { page.step(1) }
            Btn(icon = "external-link", fill = Fill.Ghost, size = Big.S, tip = tr("ブラウザで開く"), tag = "browser-external", enabled = page.page != null) {
                leave { page.page?.let(m::browse) }
            }
            FetchedButton(m)
            Btn(icon = "file-search", fill = Fill.Ghost, size = Big.S, tip = tr("ページの操作"), tag = "browser-menu", enabled = page.page != null) {
                leave { pageMenu(m, page, context, at) }
            }
        }
        for (row in cells.chunked(4)) Row(Modifier.fillMaxWidth()) {
            for ((name, button) in row) Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                button()
                Txt(name, size = Size.XS, lines = 1)
            }
            repeat(4 - row.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

fun Mobile.headerMenu(at: Rect) = layers.menu(at, listOfNotNull(
    if (lockEnabled) Choice(tr("ロックする"), "lock") { lock() } else null,
    Choice(tr("元に戻す"), "undo-2") { askUndo(false) },
    Choice(tr("やり直す"), "redo-2") { askUndo(true) },
    Choice(tr("新しいウィンドウ"), "app-window") { pickPane() },
    Choice(tr("設定"), "settings") { settings() },
    Choice(tr("キー操作"), "keyboard") { keys() },
))

fun Mobile.toggleBot() {
    window.menu = false
    if (window.place.kind == "bot") {
        if (!window.move(true)) window.go(Place())
    } else window.go(Place("bot", base.text("mainBotId")))
}

fun Mobile.pickPane() {
    val items = panes()
    layers.dialog(tr("新しいウィンドウ"), tall = true, bare = true) { layer ->
        PanePicker(items.keys.toList()) { chosen, here ->
            layers.close(layer)
            window.menu = false
            val place = items.getValue(chosen)
            if (here) window.go(place) else addWindow(place)
        }
    }
}

private val Place.preview get() = when (kind) {
    "list" -> tr("タスク一覧・検索・絞り込み")
    "bot" -> tr("bot との会話・履歴")
    "terminal" -> tr("端末内のコマンド・PC 接続")
    "browser" -> tr("Web ページ・ダウンロード")
    "chats" -> tr("会話を探して開く")
    "timer" -> tr("カウントダウン・ストップウォッチ")
    "pomodoro" -> tr("集中と休憩の繰り返し")
    else -> tr("期限が近いタスク・ワークスペース")
}

@Composable
private fun PanePicker(items: List<Choice>, open: (Choice, Boolean) -> Unit) {
    val layers = LocalLayers.current
    var query by remember { mutableStateOf("") }
    val rows = items.withIndex().filter { (it.value.label + it.value.kind).contains(query.trim(), true) }.map { it.index.toString() to it.value }
    Column(Modifier.fillMaxSize().padding(horizontal = s(4)), Arrangement.spacedBy(s(2))) {
        Column(Modifier.fillMaxWidth().weight(1f).verticalScroll(rememberScrollState()), Arrangement.spacedBy(s(1))) {
            if (rows.isEmpty()) Quiet(tr("一致する候補がありません"))
            Rolling(rows) { item ->
                var bounds by remember { mutableStateOf(Rect.Zero) }
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp).keep { bounds = it }
                        .press("menu:" + item.label, active = C.pressed, corner = Round.md, hold = {
                            layers.menu(bounds, listOf(
                                Choice(tr("新しいウィンドウで開く"), "app-window") { open(item, false) },
                                Choice(tr("今のウィンドウで開く"), "replace") { open(item, true) },
                            ), Corner.Free)
                        }) { open(item, false) }
                        .padding(horizontal = s(2)),
                    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
                ) {
                    if (item.face != null) Face(item.face, rem(1.1f))
                    else Icon(item.icon, size = rem(1.1f), tint = item.tint ?: C.foreground)
                    Txt(item.label, Modifier.weight(1f), lines = 1)
                }
            }
        }
        Entry(query, { query = it }, Modifier.fillMaxWidth(), tr("カラムを検索"), tag = "pane-search", icon = "search", clear = true)
    }
}

private fun Mobile.panes(): Map<Choice, Place> {
    fun open(name: String, icon: String, place: Place, color: Color? = null, face: JSONObject? = null) =
        Choice(name, icon, kind = place.preview, tint = color, face = face) to place
    val items = mutableListOf(
        open(tr("ホーム"), "house", Place()),
        open(tr("すべてのタスク"), "list-todo", Place("list", "all")),
        open(tr("未所属"), "inbox", Place("list", "unfiled")),
    )
    for (row in shell.rows("workspaces")) items += open(row.text("name"), row.text("icon"), Place("list", row.text("id")), tint(row.text("tint"), C.foreground))
    for (row in shell.rows("bots")) items += open(row.text("name"), "", Place("bot", row.text("id")), face = row)
    items += open(tr("ターミナル"), "square-terminal", Place("terminal"))
    items += open(tr("ブラウザ"), "globe", Place("browser"))
    items += open(tr("会話の一覧"), "history", Place("chats"))
    items += open(tr("タイマー"), "alarm-clock", Place("timer"))
    items += open(tr("ポモドーロ"), "timer", Place("pomodoro"))
    return items.toMap()
}

@Composable
private fun Tabs(m: Mobile) {
    if (m.windows.size < 2) return
    val layers = LocalLayers.current
    Snug {
        Row(
            Modifier.fillMaxWidth().background(glass(C.sidebar)).bottomLine().horizontalScroll(rememberScrollState()),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            StripRow(m, m.strip, 0.dp) { index ->
                m.windows.getOrNull(index)?.let { window ->
                    val on = index == m.active
                    val spot = m.spot(window)
                    val title = window.name.ifEmpty { spot.title }
                    val naming = "tab:${window.key}"
                    var bounds by remember { mutableStateOf(Rect.Zero) }
                    val color = if (on) C.accentText else C.mutedText
                    Row(
                        Modifier.keep { bounds = it }.semantics { selected = on }.press(
                            "tab:$index", base = if (on) C.accent else Color.Transparent, active = C.accent,
                            hold = {
                                layers.menu(bounds, listOfNotNull(
                                    Choice(tr("複製"), "copy") { m.copyWindow(index) },
                                    Choice(tr("名前を変更"), "pencil") { m.naming = naming },
                                    if (index > 0) Choice(tr("左へ移動"), "arrow-left") { m.moveWindow(index, index - 1) } else null,
                                    if (index < m.windows.lastIndex) Choice(tr("右へ移動"), "arrow-right") { m.moveWindow(index, index + 1) } else null,
                                    Choice(kind = "line"),
                                ) + (if (window.place.tabbed || m.strip.group(window.key) != null) m.strip.choices(m, window.key) + Choice(kind = "line") else emptyList()) +
                                    Choice(tr("閉じる"), "x") { m.closeWindow(index) }, Corner.Free)
                            },
                        ) { m.select(index) }.height(maxOf(rem(2.2f), TOUCH)).padding(start = s(3)),
                        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
                    ) {
                        Ink(color) {
                            SpotIcon(spot, rem(.95f))
                            Name(m, naming, title, Modifier.widthIn(max = 130.dp), blank = true) {
                                window.name = if (it == spot.title) "" else it
                                m.saveWindows()
                            }
                        }
                        RemoveX(tr("{name} を閉じる", "name" to title), "tab-close:$index") { m.closeWindow(index) }
                    }
                }
            }
            Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = tr("タブを追加"), tag = "tab-add", run = { m.pickPane() })
        }
    }
}

private val MENU = Place("menu")

private class Turning(private val m: Mobile, private val window: Window, private val scope: CoroutineScope) {
    val shown get() = if (window.menu) MENU else window.place
    var beyond by mutableStateOf<Place?>(null)
        private set
    var onward = false
        private set
    private var wide = 1f
    var far by mutableFloatStateOf(0f)
        private set
    val aside get() = far + if (onward) wide else -wide

    private fun next(right: Boolean): Place? = when {
        window.task.isNotEmpty() -> null
        window.menu -> if (right) null else window.place
        right -> window.back.lastOrNull() ?: MENU
        else -> window.ahead.lastOrNull()
    }

    fun start(right: Boolean, width: Float): Boolean {
        val target = next(right)
        if (beyond != null || target == null) return false
        m.layers.blur()
        wide = width
        onward = !right
        beyond = target
        return true
    }

    fun drag(by: Float) {
        if (beyond != shown) far = if (onward) by.coerceIn(-wide, 0f) else by.coerceIn(0f, wide)
    }

    fun release(opens: Boolean) {
        val target = beyond ?: return
        val from = shown
        scope.launch {
            val end = if (!opens || target == from) 0f else if (onward) -wide else wide
            animate(far, end, animationSpec = tween(Look.span((m.shell.optDouble("backTime", 0.2) * 1000).toInt()), easing = Quint)) { value, _ -> far = value }
            if (opens && shown == from && next(!onward) == target) when {
                target == MENU -> window.menu = true
                from == MENU -> window.menu = false
                else -> window.move(!onward)
            }
            beyond = null
            far = 0f
        }
    }
}

@Composable
private fun Page(m: Mobile, window: Window) {
    val scope = rememberCoroutineScope()
    val turning = remember { Turning(m, window, scope) }
    val density = LocalDensity.current
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = constraints.maxWidth.toFloat()
        val beside = Look.beside && window.place.kind == "list" && maxWidth >= 700.dp
        val pulled = Modifier.pulls(
            { turning.start(it, wide) }, turning::drag,
            { far, speed -> turning.release(density.run { if (turning.onward) flung(-far, -speed) else flung(far, speed) }) },
        )
        if (!beside) {
            Inside(m, window, turning, pulled.covered(window.task.isNotEmpty()))
            Sheet(window.task, { window.task = "" }) { id -> TaskSheet(m, window, id) }
            return@BoxWithConstraints
        }
        Row(Modifier.fillMaxSize().then(pulled)) {
            if (Look.columns == 3) Box(Modifier.width(rem(15)).testTag("column-menu")) { MenuPage(m, window) }
            Box(Modifier.weight(1f).leftLine().testTag("column-list")) { Inside(m, window, turning, Modifier) }
            if (window.task.isNotEmpty()) Box(Modifier.weight(1f).leftLine().testTag("column-task")) { key(window.task) { TaskSheet(m, window, window.task) } }
        }
    }
}

@Composable
private fun Inside(m: Mobile, window: Window, turning: Turning, modifier: Modifier) {
    val shown = turning.shown
    Box(modifier.fillMaxSize().clipToBounds()) {
        for (place in listOfNotNull(shown, turning.beyond).distinctBy { it.page }) key(place.page) {
            val come = remember { Animatable(if (place == shown) 0f else 1f) }
            LaunchedEffect(Unit) { come.animateTo(1f, tween(Look.span(160), easing = Quint)) }
            Box(
                Modifier.fillMaxSize().graphicsLayer {
                    alpha = come.value
                    translationX = if (place == turning.shown) turning.far else turning.aside
                    translationY = (1f - come.value) * 16
                }.then(if (place == shown) Modifier else Modifier.clearAndSetSemantics { testTag = "beside" }),
            ) { Shown(m, window, place) }
        }
    }
}

@Composable
private fun Shown(m: Mobile, window: Window, place: Place) {
    when (place.kind) {
        "menu" -> MenuPage(m, window)
        "home" -> HomePage(m, window)
        "list" -> ListPage(m, window, place.id)
        "bot" -> BotPage(m, window, place)
        "artifact" -> ArtifactPage(m, window, place.id)
        "terminal", "browser" -> TerminalPage(m, window)
        "timer" -> TimerPage(m)
        "pomodoro" -> PomodoroPage(m)
        "chats" -> ChatsPage(m, window)
        else -> HomePage(m, window)
    }
}

@Composable
private fun Sheet(id: String, leave: () -> Unit, content: @Composable (String) -> Unit) {
    val shown = remember { Animatable(if (id.isEmpty()) 0f else 1f) }
    var last by remember { mutableStateOf(id) }
    var pulled by remember { mutableFloatStateOf(0f) }
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    LaunchedEffect(id) {
        if (id.isNotEmpty()) {
            last = id
            pulled = 0f
            shown.animateTo(1f, tween(Look.span(200), easing = Quint))
        } else if (last.isNotEmpty()) {
            shown.animateTo(0f, tween(Look.span(150), easing = Quint))
            last = ""
            pulled = 0f
        }
    }
    val at = id.ifEmpty { last }
    if (at.isEmpty()) return
    Box(
        Modifier.fillMaxSize().graphicsLayer {
            alpha = shown.value
            translationX = (1f - shown.value) * 48.dp.toPx() + pulled
        }.testTag("task-layer").background(C.background).pointerInput(Unit) { detectTapGestures { } }.pulls({ it && id.isNotEmpty() }, { pulled = maxOf(0f, it) }) { far, speed ->
            if (density.flung(far, speed)) leave()
            else scope.launch { animate(pulled, 0f, animationSpec = tween(Look.span(200), easing = Quint)) { value, _ -> pulled = value } }
        },
    ) {
        if (Look.scene.isNotEmpty()) Backdrop()
        key(at) { content(at) }
    }
}

fun Mobile.whereabouts(window: Window): String {
    val query = if (window.place.kind == "list") window.query(window.place.id).text("q") else ""
    return listOf(if (window.name.isEmpty()) "" else spot(window).title, query).filter { it.isNotEmpty() }.joinToString("　")
}

@Composable
private fun WindowRow(m: Mobile, window: Window, index: Int) {
    val on = index == m.active
    val spot = m.spot(window)
    val title = window.name.ifEmpty { spot.title }
    val under = m.whereabouts(window)
    val naming = "row:${window.key}"
    val closes = m.windows.size > 1
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val close = {
        val open = m.window.menu
        m.closeWindow(index)
        m.window.menu = open
    }
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
        Row(
            Modifier.fillMaxWidth().keep { bounds = it }.semantics { selected = on }.press(
                "window:$index", base = if (on) C.accent else Color.Transparent, active = C.sidebarAccent, corner = Round.md,
                hold = {
                    m.layers.menu(bounds, listOfNotNull(
                        Choice(tr("複製"), "copy") {
                            m.window.menu = false
                            m.copyWindow(index)
                        },
                        Choice(tr("名前を変更"), "pencil") { m.naming = naming },
                        if (index > 0) Choice(tr("上へ移動"), "arrow-up") { m.moveWindow(index, index - 1) } else null,
                        if (index < m.windows.lastIndex) Choice(tr("下へ移動"), "arrow-down") { m.moveWindow(index, index + 1) } else null,
                        if (closes) Choice(kind = "line") else null,
                        if (closes) Choice(tr("閉じる"), "x", run = close) else null,
                    ), Corner.Free)
                },
            ) {
                m.window.menu = false
                m.select(index)
            }.heightIn(min = 48.dp).padding(start = s(3), end = if (closes) TOUCH else s(3)).padding(vertical = s(1)),
            Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
        ) {
            Ink(if (on) C.accentText else C.foreground) {
                SpotIcon(spot, u(18))
                Column(Modifier.weight(1f)) {
                    Name(m, naming, title, blank = true) {
                        window.name = if (it == spot.title) "" else it
                        m.saveWindows()
                    }
                    if (under.isNotEmpty()) Quiet(under, Modifier.testTag("window-place:$index"), lines = 1)
                }
            }
        }
        if (closes) RemoveX(tr("{name} を閉じる", "name" to title), "window-close:$index", close)
    }
}

@Composable
private fun MenuPage(m: Mobile, window: Window) {
    val place = window.place
    val shell = m.shell
    val layers = LocalLayers.current
    var whole by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(350)
        whole = true
    }
    val first = if (whole) Int.MAX_VALUE else (LocalConfiguration.current.screenHeightDp / u(30).value).toInt()
    Column(
        Modifier.fillMaxSize().background(glass(C.sidebar)).clearOfKeys().verticalScroll(rememberScrollState()).foot().padding(s(3)).testTag("menu-page"),
        Arrangement.spacedBy(s(1)),
    ) {
        Box(Modifier.padding(horizontal = s(3), vertical = s(1))) { AppMark(Size.BASE) }
        val go = { next: Place -> { window.go(next) } }
        Group(tr("ウィンドウ"), "app-window")
        Rolling(m.windows.mapIndexed { index, item -> item.key to (item to index) }) { (item, index) -> WindowRow(m, item, index) }
        NavLink(tr("新しいウィンドウ"), "plus", tag = "window-new") { m.pickPane() }
        Box(Modifier.fillMaxWidth().padding(horizontal = s(3), vertical = s(1)).height(1.dp).background(C.border))
        NavLink(tr("ホーム"), "house", place.kind == "home", run = go(Place()))
        NavLink(tr("通知"), "bell", count = shell.optInt("unread")) { m.notices() }
        NavLink(tr("アーティファクト"), "panels-top-left") { m.artifacts() }
        if (m.drafts.left.isNotEmpty()) NavLink(tr("書きかけ"), "pen", count = m.drafts.left.size) { m.unfinished() }
        NavLink(tr("すべてのタスク"), "list-todo", place == Place("list", "all"), run = go(Place("list", "all")))
        NavLink(tr("未所属"), "inbox", place == Place("list", "unfiled"), run = go(Place("list", "unfiled")))
        NavLink(tr("チュートリアル"), "circle-question-mark") { m.startTutorial() }
        Group(tr("ワークスペース"), "layers", tr("ワークスペースを追加")) { m.act("new_workspace") { m.naming = it.text("id") } }
        val spaces = shell.rows("workspaces")
        val hidden = mutableSetOf<String>()
        if (spaces.isNotEmpty()) Column(Modifier.padding(start = s(5)).leftLine().padding(start = s(2)), Arrangement.spacedBy(s(.5f))) {
            val open = spaces.filter { space ->
                val buried = space.text("parent") in hidden
                if (buried || space.text("id") in window.folded) hidden += space.text("id")
                !buried
            }
            Rolling(open.map { it.text("id") to it }, first) { space ->
                val id = space.text("id")
                SpaceRow(m, window, space, place == Place("list", id), id in window.folded)
            }
        }
        val folded = "bots" in window.folded
        Group("bots", if (folded) "chevron-right" else "bot", tr("bot を追加"), { if (folded) window.folded.remove("bots") else window.folded.add("bots") }) {
            m.act("new_bot") { m.naming = it.text("id") }
        }
        Unfold(!folded) { Column(Modifier.padding(start = s(5)).leftLine().padding(start = s(2)), Arrangement.spacedBy(s(.5f))) {
            Rolling(shell.rows("bots").map { it.text("id") to it }, max(0, first - spaces.size)) { bot ->
                val id = bot.text("id")
                TreeRow(
                    m, id, "bot:$id", "bot-menu:$id", place.kind == "bot" && m.bot(place.id)?.text("id") == id, { m.menuOf(it, "bot", "id" to id) },
                    { window.go(Place("bot", id)) }, Modifier.padding(start = s(4)), u(5.2f),
                ) {
                    Face(bot, u(24), busy = m.talks.values.any { it.bot == id && it.running }, round = false)
                    Name(m, id, bot.text("name"), Modifier.weight(1f), boxed = true) { m.act("rename_bot", "id" to id, "text" to it) }
                }
            }
        } }
    }
}

@Composable
private fun Group(name: String, icon: String, add: String = "", fold: (() -> Unit)? = null, run: () -> Unit = {}) = Row(
    Modifier.fillMaxWidth().padding(start = s(3), end = s(3), top = s(3)), Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    Row(
        Modifier.weight(1f).then(if (fold == null) Modifier else Modifier.press("group:$name", run = fold)).heightIn(min = u(20)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Icon(icon, size = rem(.75f), tint = C.mutedText)
        Quiet(name, Modifier.weight(1f), lines = 1)
    }
    if (add.isNotEmpty()) Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = add, run = run)
}

@Composable
private fun TreeRow(
    m: Mobile, id: String, tag: String, more: String, on: Boolean, menu: (Rect) -> Unit, go: () -> Unit, modifier: Modifier = Modifier, tight: Dp = u(3.2f),
    content: @Composable RowScope.() -> Unit,
) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val naming = m.naming == id
    Box(modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
        Row(
            Modifier.fillMaxWidth().keep { bounds = it }
                .press(tag, base = if (on || naming) C.accent else Color.Transparent, active = C.sidebarAccent, corner = Round.md, hold = { menu(bounds) }, run = go)
                .heightIn(min = TOUCH).padding(start = s(3), end = if (naming) s(3) else TOUCH).padding(vertical = if (naming) tight else s(2)),
            Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
        ) { Ink(if (on || naming) C.accentText else C.foreground) { content() } }
        if (!naming) Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.S, tip = tr("メニュー"), tag = more, place = menu) {}
    }
}

@Composable
private fun SpaceRow(m: Mobile, window: Window, space: JSONObject, on: Boolean, folded: Boolean) {
    val id = space.text("id")
    Row(Modifier.fillMaxWidth().padding(start = u(12) * space.optInt("depth")).height(IntrinsicSize.Min), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.width(u(14)).fillMaxHeight().wrapContentWidth(Alignment.End, true)) {
            if (space.optBoolean("children")) Box(
                Modifier.width(u(22)).fillMaxHeight().press("fold:$id", if (folded) tr("開く") else tr("折りたたむ"), active = C.muted, corner = Round.md) {
                    if (folded) window.folded.remove(id) else window.folded.add(id)
                },
                contentAlignment = Alignment.Center,
            ) { Icon(if (folded) "chevron-right" else "chevron-down", size = rem(.75f), tint = C.mutedText) }
        }
        TreeRow(m, id, "space:$id", "space-menu:$id", on, { m.menuOf(it, "workspace", "id" to id) }, { window.go(Place("list", id)) }) {
            Icon(space.text("icon"), size = u(14), tint = tint(space.text("tint"), ink()))
            Name(m, id, space.text("name"), Modifier.weight(1f), boxed = true) { m.act("rename_workspace", "id" to id, "text" to it) }
            if (m.naming != id) SpaceMark(m, space)
        }
    }
}

@Composable
fun Name(
    m: Mobile, id: String, name: String, modifier: Modifier = Modifier, size: Float = Size.SM, bold: Boolean = false, blank: Boolean = false, boxed: Boolean = false,
    save: (String) -> Unit,
) {
    if (m.naming != id || LocalLeaving.current) {
        Txt(name, modifier, size, bold = bold, lines = 1)
        return
    }
    var text by remember(id) { mutableStateOf(name) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(id) { focus.requestFocus() }
    val done = {
        if (m.naming == id) {
            m.naming = ""
            if ((blank || text.isNotBlank()) && text != name) save(text.trim())
        }
    }
    Entry(
        text, { text = it }, if (boxed) modifier.bleed(u(8)) else modifier, tip = tr("名前"), tag = "name", focus = focus, all = true, bare = !boxed, size = size, bold = bold,
        leave = done, done = done,
    )
}
