package app.malakt.mobile

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
fun App(m: Mobile) {
    val context = LocalContext.current
    remember { Look.load(context.assets) }
    Look.system = LocalDensity.current.fontScale
    val system = isSystemInDarkTheme()
    Look.dark = when (Look.data.text("theme")) {
        "dark" -> true
        "light" -> false
        else -> system
    }
    if (!Look.ready) {
        Box(Modifier.fillMaxSize().background(if (system) Color(0xff09090b) else Color(0xfff4f3f4)))
        return
    }
    Host(m.layers) {
        BackHandler(m.layers.stack.isNotEmpty() || m.window.menu || m.window.task.isNotEmpty() || m.window.back.isNotEmpty()) { m.back() }
        Box(Modifier.fillMaxSize().background(C.background)) {
            Backdrop()
            if (m.locked) LockScreen(m)
            else Column(Modifier.fillMaxSize().testTag("shell")) {
                HeaderBar(m)
                Tabs(m)
                Box(
                    Modifier.weight(1f).fillMaxWidth().clipToBounds()
                        .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)),
                ) { key(m.window.key) { Page(m, m.window) } }
            }
        }
    }
}

fun Mobile.back() {
    if (layers.back()) return
    when {
        window.menu -> window.menu = false
        window.task.isNotEmpty() -> window.task = ""
        else -> window.move(true)
    }
}

@Composable
fun LockScreen(m: Mobile) {
    val activity = LocalContext.current as Main
    Column(
        Modifier.fillMaxSize().safeDrawingPadding(), Arrangement.spacedBy(s(4), Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Txt("ロックされています", size = Size.XL, bold = true)
        Btn("パスキーで解除", "fingerprint-pattern", fill = Fill.Primary, tag = "unlock") { activity.authenticate(null) }
        val names = m.profiles.keys().asSequence().toList()
        if (names.size > 1) Btn(m.profiles.text(m.profile), "user", fill = Fill.Ghost, more = true, tag = "profile", modifier = Modifier.widthIn(max = 260.dp), place = {
            m.layers.menu(it, names.map { key -> Choice(m.profiles.text(key), checked = key == m.profile) { m.selectProfile(key) } })
        }) {}
    }
}

class Spot(val title: String, val icon: String = "", val tint: Color? = null, val face: JSONObject? = null)

fun Mobile.space(id: String) = shell.rows("workspaces").firstOrNull { it.text("id") == id }
fun Mobile.bot(id: String) = shell.rows("bots").let { rows -> rows.firstOrNull { it.text("id") == id } ?: rows.firstOrNull { it.optBoolean("main") } }

fun Mobile.spot(window: Window): Spot {
    val place = window.place
    return when (place.kind) {
        "home" -> Spot("ホーム", "house")
        "list" -> when (place.id) {
            "all" -> Spot("すべてのタスク", "list-todo")
            "unfiled" -> Spot("未所属のタスク", "inbox")
            else -> space(place.id)?.let { Spot(it.text("name"), it.text("icon"), tint(it.text("tint"), C.foreground)) } ?: Spot("ワークスペース", "folder")
        }
        "bot" -> bot(place.id)?.let { Spot(it.text("name"), face = it) } ?: Spot("bot", "bot")
        "artifacts" -> Spot("アーティファクト", "panels-top-left")
        "artifact" -> Spot(window.title.ifEmpty { "アーティファクト" }, "panels-top-left")
        "terminal" -> Spot("ターミナル", "square-terminal")
        "browser" -> Spot(window.title.ifEmpty { "ブラウザ" }, "globe")
        "timer" -> Spot("タイマー", "alarm-clock")
        "pomodoro" -> Spot("ポモドーロ", "timer")
        else -> Spot("会話の一覧", "history")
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
    val spot = m.spot(window)
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        Modifier.fillMaxWidth().background(glass(C.background)).bottomLine().keep { bounds = it }
            .pointerInput(Unit) { detectTapGestures(onLongPress = { m.headerMenu(bounds.copy(right = bounds.left)) }) }
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))
            .height(HEADER).padding(horizontal = s(2)),
        Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
    ) {
        Row(Modifier.weight(1f), Arrangement.spacedBy(s(2)), Alignment.CenterVertically) {
            Btn(icon = "menu", fill = Fill.Ghost, size = Big.S, tip = "メニュー", on = window.menu) { window.menu = !window.menu }
            MainStar()
            if (spot.tint != null || spot.face != null) SpotIcon(spot, u(18))
            Txt(spot.title, Modifier.weight(1f).testTag("title"), Size.BASE, bold = true, lines = 1)
        }
        val theme = Look.data.text("theme")
        val icons = listOf(Triple("light", "ライト", "sun"), Triple("dark", "ダーク", "moon"), Triple("system", "システムに合わせる", "monitor"))
        Btn(icon = icons.first { it.first == theme }.third, fill = Fill.Ghost, size = Big.S, tip = "配色", place = { at ->
            m.layers.menu(at, icons.map { (id, name, icon) -> Choice(name, icon, theme == id) { m.act("theme", "value" to id) } })
        }) {}
        Btn(icon = "columns-2", fill = Fill.Ghost, size = Big.S, tip = "タブを追加", place = { m.pickPane(it) }) {}
        val busy = m.talks.values.any { it.running } || m.arranging.values.any { it.isEmpty() }
        Btn(icon = "bot", fill = Fill.Ghost, size = Big.S, tip = "bots", busy = busy) { m.toggleBot() }
        Box {
            Btn(icon = "bell", fill = Fill.Ghost, size = Big.S, tip = "通知") { m.notices() }
            Count(m.shell.optInt("unread"), Modifier.align(Alignment.TopEnd).offset(5.dp, (-5).dp), small = true)
        }
        Btn(icon = "user", fill = Fill.Ghost, size = Big.S, tip = "プロファイル", place = { m.profileMenu(it) }) {}
        Btn(icon = "settings", fill = Fill.Ghost, size = Big.S, tip = "設定") { m.settings() }
    }
}

fun Mobile.headerMenu(at: Rect) = layers.menu(at, listOfNotNull(
    if (lockEnabled) Choice("ロックする", "lock") { lock() } else null,
    Choice("新しいタブ", "app-window", menu = panes()),
    Choice("設定", "settings") { settings() },
    Choice("キー操作", "keyboard") { keys() },
))

fun Mobile.toggleBot() {
    window.menu = false
    if (window.place.kind == "bot") {
        if (!window.move(true)) window.go(Place())
    } else window.go(Place("bot", base.text("mainBotId")))
}

fun Mobile.pickPane(at: Rect) = layers.menu(at, panes())

private fun Mobile.panes(): List<Choice> {
    val open = { place: Place -> { addWindow(place) } }
    val items = mutableListOf(
        Choice("ホーム", "house", run = open(Place())),
        Choice("すべてのタスク", "list-todo", run = open(Place("list", "all"))),
        Choice("未所属", "inbox", run = open(Place("list", "unfiled"))),
    )
    for (space in shell.rows("workspaces")) items += Choice(space.text("name"), space.text("icon"), tint = tint(space.text("tint"), C.foreground), run = open(Place("list", space.text("id"))))
    for (bot in shell.rows("bots")) items += Choice(bot.text("name"), face = bot, run = open(Place("bot", bot.text("id"))))
    items += Choice("アーティファクト", "panels-top-left", run = open(Place("artifacts")))
    items += Choice("ターミナル", "square-terminal", run = open(Place("terminal")))
    items += Choice("ブラウザ", "globe", run = open(Place("browser")))
    items += Choice("タイマー", "alarm-clock", run = open(Place("timer")))
    items += Choice("ポモドーロ", "timer", run = open(Place("pomodoro")))
    return items
}

@Composable
private fun Tabs(m: Mobile) {
    if (m.windows.size < 2) return
    val layers = LocalLayers.current
    Row(
        Modifier.fillMaxWidth().background(glass(C.sidebar)).bottomLine().horizontalScroll(rememberScrollState()),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        m.windows.forEachIndexed { index, window ->
            key(window.key) {
                val on = index == m.active
                val spot = m.spot(window)
                val title = window.name.ifEmpty { spot.title }
                val naming = "tab:${window.key}"
                var bounds by remember { mutableStateOf(Rect.Zero) }
                val color = if (on) C.accentText else C.mutedText
                Row(
                    Modifier.keep { bounds = it }.press(
                        "tab:$index", base = if (on) C.accent else Color.Transparent, active = C.accent,
                        hold = {
                            layers.menu(bounds, listOfNotNull(
                                Choice("複製", "copy") { m.copyWindow(index) },
                                Choice("名前を変更", "pencil") { m.naming = naming },
                                if (index > 0) Choice("左へ移動", "arrow-left") { m.moveWindow(index, index - 1) } else null,
                                if (index < m.windows.lastIndex) Choice("右へ移動", "arrow-right") { m.moveWindow(index, index + 1) } else null,
                                Choice(kind = "line"),
                                Choice("閉じる", "x") { m.closeWindow(index) },
                            ))
                        },
                    ) { m.select(index) }.height(rem(2.2f)).padding(start = s(3), end = s(1)),
                    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
                ) {
                    Ink(color) {
                        SpotIcon(spot, rem(.95f))
                        Name(m, naming, title, Modifier.widthIn(max = 130.dp), blank = true) {
                            window.name = if (it == spot.title) "" else it
                            m.saveWindows()
                        }
                    }
                    RemoveX("$title を閉じる", "tab-close:$index") { m.closeWindow(index) }
                }
            }
        }
        Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = "タブを追加", tag = "tab-add", modifier = Modifier.padding(horizontal = s(1)), place = { m.pickPane(it) }) {}
    }
}

@Composable
private fun Page(m: Mobile, window: Window) {
    val place = window.place
    AnimatedContent(
        if (window.menu) Place("menu") else place,
        Modifier.covered(window.task.isNotEmpty()),
        transitionSpec = {
            (fadeIn(tween(160, easing = Quint)) + slideInVertically(tween(160, easing = Quint)) { 16 }) togetherWith fadeOut(tween(60))
        },
        label = "",
    ) { shown ->
        when (shown.kind) {
            "menu" -> MenuPage(m, window)
            "home" -> HomePage(m, window)
            "list" -> ListPage(m, window, shown.id)
            "bot" -> BotPage(m, window, shown)
            "artifacts" -> ArtifactsPage(m, window)
            "artifact" -> ArtifactPage(m, window, shown.id)
            "terminal" -> TerminalPage(m, window)
            "browser" -> BrowserPage(m, window)
            "timer" -> TimerPage(m)
            "pomodoro" -> PomodoroPage(m)
            else -> HomePage(m, window)
        }
    }
    Sheet(window.task, { window.task = "" }) { id -> TaskSheet(m, window, id) }
}

@Composable
private fun Sheet(id: String, leave: () -> Unit, content: @Composable (String) -> Unit) {
    val shown = remember { Animatable(if (id.isEmpty()) 0f else 1f) }
    var last by remember { mutableStateOf(id) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(id) {
        if (id.isNotEmpty()) {
            last = id
            shown.animateTo(1f, tween(200, easing = Quint))
        } else if (last.isNotEmpty()) {
            shown.animateTo(0f, tween(150, easing = Quint))
            last = ""
        }
    }
    val at = id.ifEmpty { last }
    if (at.isEmpty()) return
    Box(
        Modifier.fillMaxSize().graphicsLayer {
            alpha = shown.value
            translationX = (1f - shown.value) * 48.dp.toPx()
        }.background(C.background).pointerInput(Unit) { detectTapGestures { } }.edgeBack({ delta ->
            scope.launch { shown.snapTo((shown.value - delta / 700f).coerceIn(0f, 1f)) }
        }) { if (shown.value < .7f) leave() else scope.launch { shown.animateTo(1f, tween(150, easing = Quint)) } },
    ) {
        if (Look.scene.isNotEmpty()) Backdrop()
        key(at) { content(at) }
    }
}

@Composable
private fun MenuPage(m: Mobile, window: Window) {
    val place = window.place
    val shell = m.shell
    val layers = LocalLayers.current
    Column(
        Modifier.fillMaxSize().background(glass(C.sidebar)).verticalScroll(rememberScrollState()).padding(s(3)).testTag("menu-page"),
        Arrangement.spacedBy(s(1)),
    ) {
        val go = { next: Place -> { window.go(next) } }
        NavLink("ホーム", "house", place.kind == "home", run = go(Place()))
        NavLink("通知", "bell", count = shell.optInt("unread")) { m.notices() }
        NavLink("アーティファクト", "panels-top-left", place.kind == "artifacts", run = go(Place("artifacts")))
        NavLink("すべてのタスク", "list-todo", place == Place("list", "all"), run = go(Place("list", "all")))
        NavLink("未所属", "inbox", place == Place("list", "unfiled"), run = go(Place("list", "unfiled")))
        Group("ワークスペース", "layers", "ワークスペースを追加") { m.act("new_workspace") { m.naming = it.text("id") } }
        val spaces = shell.rows("workspaces")
        val hidden = mutableSetOf<String>()
        if (spaces.isNotEmpty()) Column(Modifier.padding(start = s(5)).leftLine().padding(start = s(2)), Arrangement.spacedBy(s(.5f))) {
            for (space in spaces) {
                val id = space.text("id")
                if (space.text("parent") in hidden) {
                    hidden += id
                    continue
                }
                val folded = id in window.folded
                if (folded) hidden += id
                key(id) { SpaceRow(m, window, space, place == Place("list", id), folded) }
            }
        }
        Group("bots", "bot", "bot を追加") { m.act("new_bot") { m.naming = it.text("id") } }
        Column(Modifier.padding(start = s(5)).leftLine().padding(start = s(2)), Arrangement.spacedBy(s(.5f))) {
            for (bot in shell.rows("bots")) key(bot.text("id")) {
                val id = bot.text("id")
                val on = place.kind == "bot" && m.bot(place.id)?.text("id") == id
                var bounds by remember { mutableStateOf(Rect.Zero) }
                val menu = { m.menuOf(bounds, "bot", "id" to id) }
                Row(
                    Modifier.fillMaxWidth().keep { bounds = it }.press("bot:$id", base = if (on) C.accent else Color.Transparent, active = C.sidebarAccent, corner = Round.md, hold = menu) { window.go(Place("bot", id)) }
                        .heightIn(min = u(36)).padding(start = s(6), end = s(1)),
                    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
                ) {
                    Face(bot, u(24), busy = m.talks.values.any { it.bot == id && it.running }, round = false)
                    Name(m, id, bot.text("name"), Modifier.weight(1f)) { m.act("rename_bot", "id" to id, "text" to it) }
                    Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.XS, tip = "メニュー", tag = "bot-menu:$id") { menu() }
                }
            }
        }
    }
}

@Composable
private fun Group(name: String, icon: String, add: String = "", run: () -> Unit = {}) = Row(
    Modifier.fillMaxWidth().padding(start = s(3), end = s(1), top = s(3)).heightIn(min = rem(1.5f)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    Icon(icon, size = rem(.75f), tint = C.mutedText)
    Quiet(name, Modifier.weight(1f), lines = 1)
    if (add.isNotEmpty()) Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = add, run = run)
}

@Composable
private fun SpaceRow(m: Mobile, window: Window, space: JSONObject, on: Boolean, folded: Boolean) {
    val id = space.text("id")
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val menu = { m.menuOf(bounds, "workspace", "id" to id) }
    Row(
        Modifier.fillMaxWidth().keep { bounds = it }.press("space:$id", base = if (on) C.accent else Color.Transparent, active = C.sidebarAccent, corner = Round.md, hold = menu) { window.go(Place("list", id)) }
            .heightIn(min = u(33)).padding(start = u(12) * space.optInt("depth"), end = s(1)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Box(Modifier.width(22.dp)) {
            if (space.optBoolean("children")) Btn(icon = if (folded) "chevron-right" else "chevron-down", fill = Fill.Ghost, size = Big.XS, tip = if (folded) "開く" else "折りたたむ", tag = "fold:$id") {
                if (folded) window.folded.remove(id) else window.folded.add(id)
            }
        }
        Icon(space.text("icon"), size = u(14), tint = tint(space.text("tint"), C.foreground))
        Name(m, id, space.text("name"), Modifier.weight(1f)) { m.act("rename_workspace", "id" to id, "text" to it) }
        if (space.optBoolean("synced")) Icon("calendar-sync", size = rem(.75f), tint = C.mutedText)
        Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.XS, tip = "メニュー", tag = "space-menu:$id") { menu() }
    }
}

@Composable
fun Name(m: Mobile, id: String, name: String, modifier: Modifier = Modifier, size: Float = Size.SM, bold: Boolean = false, blank: Boolean = false, save: (String) -> Unit) {
    if (m.naming != id) {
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
    Entry(text, { text = it }, modifier, tip = "名前", tag = "name", focus = focus, all = true, bare = true, size = size, bold = bold, leave = done, done = done)
}
