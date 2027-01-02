package app.malakt.mobile

import android.provider.OpenableColumns
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia.ImageOnly
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import java.nio.ByteBuffer
import java.nio.charset.CodingErrorAction
import kotlin.math.floor
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import org.json.JSONObject

private val ORB get() = reach(u(32))
private val BAR get() = maxOf(u(48), ORB + 12.dp) + 1.dp
private val CURVE get() = u(18)
private val TURNS = setOf("error", "choices", "refs", "files", "agent", "talk", "thread", "agents")
private val LocalOrb = compositionLocalOf<Dp?> { null }

fun orbThatFits(room: Dp, orbs: Int, pill: Dp, most: Dp): Dp {
    val share = (room - pill - u(4) * orbs) / orbs
    return maxOf(TOUCH, minOf(most, floor(share.value).dp))
}

@Composable
fun Orb(icon: String, tip: String, fill: Color = C.secondary, line: Color? = C.border, tint: Color = C.secondaryText, enabled: Boolean = true, tag: String = tip, place: (Rect) -> Unit = {}, run: () -> Unit = {}) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val layers = LocalLayers.current
    Box(
        Modifier.size(LocalOrb.current ?: ORB).keep { bounds = it }
            .press(tag, tip, enabled, if (enabled) fill else fill.copy(alpha = fill.alpha * .15f), C.pressed, 99.dp, { layers.tip(tip, bounds) }, "") { place(bounds); run() }
            .then(line?.let { Modifier.border(1.dp, it, CircleShape) } ?: Modifier),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, size = grip(rem(.875f)), tint = if (enabled) tint else faint) }
}

@Composable
fun Shimmer(text: String, modifier: Modifier = Modifier) {
    if (Look.still) return Txt(text, modifier, color = C.mutedText, lines = 1)
    val band = with(LocalDensity.current) { 30.dp.toPx() }
    val at by rememberInfiniteTransition(label = "").animateFloat(0f, 1f, infiniteRepeatable(tween(1600, easing = LinearEasing)), label = "")
    var wide by remember { mutableIntStateOf(0) }
    val center = -band + at * (wide + 2 * band)
    val rest = ink().copy(alpha = .45f)
    BasicText(
        text, modifier,
        style().copy(brush = Brush.horizontalGradient(listOf(rest, ink(), rest), center - band, center + band)),
        maxLines = 1, onTextLayout = { wide = it.size.width },
    )
}

@Composable
fun Elapsed(since: Long, modifier: Modifier = Modifier) {
    var now by remember(since) { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(since) {
        while (true) {
            delay(1000)
            now = System.currentTimeMillis()
        }
    }
    val seconds = ((now - since) / 1000).coerceAtLeast(0)
    Txt("%d:%02d".format(seconds / 60, seconds % 60), modifier, color = C.mutedText, mono = true, lines = 1)
}

@Composable
fun BotPage(m: Mobile, window: Window, place: Place) {
    val bot = m.bot(place.id) ?: return
    val talk = m.talk(bot.text("id"), window, place.chat)
    var listing by remember { mutableStateOf(false) }
    LaunchedEffect(talk, m.stamp) { if (place.chat.isNotEmpty() && talk.recall.isEmpty() && talk.id.isEmpty() && talk.form == null) talk.open(place.chat) else talk.load() }
    Column(Modifier.fillMaxSize().background(glass(C.background)).testTag("bot-page")) {
        when (talk.page) {
            "settings", "bot" -> {
                SideBar(tr("AI の設定")) { talk.page = "" }
                key(talk.page, talk.bot) { SettingsPanel(m, "Ai", talk.seat, Modifier.weight(1f), if (talk.page == "bot") talk.bot else "") }
            }
            "runs" -> {
                SideBar(tr("AI の実行履歴")) { talk.page = "" }
                Runs(m, Modifier.weight(1f))
            }
            else -> {
                ChatBar(m, window, talk, bot) { listing = !listing }
                Box(Modifier.weight(1f).fillMaxWidth().clipToBounds()) {
                    Conversation(m, window, talk, bot, Modifier.fillMaxSize())
                    Listing(listing, { listing = false }) { Chats(m, window) { listing = false } }
                }
            }
        }
    }
}

@Composable
private fun BoxScope.Swept(open: Boolean, side: Float, close: () -> Unit, content: @Composable BoxScope.(Modifier) -> Unit) {
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    var slide by remember { mutableFloatStateOf(0f) }
    var settling by remember { mutableStateOf<Job?>(null) }
    LaunchedEffect(open) { if (open) slide = 0f }
    val pulled = if (!open) Modifier else Modifier.pulls({ true }, {
        settling?.cancel()
        slide = side * maxOf(0f, side * it)
    }) { far, speed ->
        if (density.flung(side * far, side * speed)) close()
        else settling = scope.launch { animate(slide, 0f, animationSpec = tween(Look.span(200), easing = Quint)) { value, _ -> slide = value } }
    }
    Box(Modifier.matchParentSize().then(pulled)) { content(Modifier.graphicsLayer { translationX = slide }) }
}

@Composable
private fun BoxScope.Listing(open: Boolean, close: () -> Unit, content: @Composable () -> Unit) {
    val time = Look.span(200)
    BackHandler(open, close)
    Swept(open, -1f, close) { moved ->
        AnimatedVisibility(open, Modifier.matchParentSize(), fadeIn(tween(time, easing = Quint)), fadeOut(tween(time, easing = Quint))) {
            Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = .3f)).tap(tag = "chats-shade", label = tr("閉じる"), run = close))
        }
        AnimatedVisibility(
            open, Modifier.matchParentSize(),
            slideInHorizontally(tween(time, easing = Quint)) { -it }, slideOutHorizontally(tween(time, easing = Quint)) { -it },
        ) {
            BoxWithConstraints(moved.fillMaxSize()) {
                Box(Modifier.width(minOf(u(260), maxWidth * .86f)).fillMaxHeight().rise(Rise.High, 0.dp).background(C.background)) {
                    content()
                    Box(Modifier.align(Alignment.CenterEnd).fillMaxHeight().width(1.dp).background(C.border))
                }
            }
        }
    }
}

@Composable
fun BoxScope.ThreadCover(m: Mobile) {
    val window = m.window
    val place = window.place
    if (place.kind != "bot" || window.task.isNotEmpty()) return
    val bot = m.bot(place.id) ?: return
    key(window.key) { Threaded(m, window, m.talk(bot.text("id"), window, place.chat), bot) }
}

@Composable
private fun BoxScope.Threaded(m: Mobile, window: Window, talk: Talk, bot: JSONObject) {
    val time = Look.span(200)
    val open = talk.branch != null && talk.page.isEmpty()
    var of by remember(talk) { mutableStateOf(talk.branch) }
    talk.branch?.let { of = it }
    val close = { talk.branch = null }
    BackHandler(open, close)
    Swept(open, 1f, close) { moved ->
        AnimatedVisibility(
            open, Modifier.matchParentSize(),
            slideInHorizontally(tween(time, easing = Quint)) { it }, slideOutHorizontally(tween(time, easing = Quint)) { it },
        ) {
            val thread = m.thread(talk, of ?: return@AnimatedVisibility, window)
            LaunchedEffect(thread, m.stamp) { thread.load() }
            Box(moved.fillMaxSize().background(C.background).pointerInput(Unit) { detectTapGestures {} }.testTag("thread")) {
                Backdrop()
                Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))) {
                    Snug {
                        Line(Modifier.fillMaxWidth().height(BAR).bottomLine().padding(horizontal = s(2)), s(2)) {
                            Orb("arrow-left", tr("チャットに戻る"), tag = "thread-close", run = close)
                            Icon("messages-square", size = rem(1))
                            Txt(tr("スレッド"), Modifier.weight(1f), lines = 1)
                        }
                    }
                    Conversation(m, window, thread, bot, Modifier.weight(1f))
                }
            }
        }
    }
}

@Composable
private fun Mark(m: Mobile, talk: Talk, row: JSONObject, modifier: Modifier) {
    val of = talk.of(row)
    val busy = m.talks.values.any { it.running && of.same(it.thread) }
    val kept = row.optJSONObject("thread")
    if (kept == null && !busy) return
    Row(
        modifier.press("thread:${of.at}", tr("スレッドを開く"), active = C.pressed, corner = Round.md) { talk.branch = of }.heightIn(min = u(28)).padding(horizontal = s(1.5f)),
        Arrangement.spacedBy(s(1.5f)), Alignment.CenterVertically,
    ) {
        m.bot(talk.bot)?.let { Face(talk.face(it), u(20), busy = busy) }
        if (kept != null) Txt(kept.text("text"), color = C.primary, lines = 1)
        if (busy) Shimmer(tr("考え中")) else if (kept?.optBoolean("failed") == true) {
            Icon("circle-alert", size = s(3.5f), tint = C.danger)
            Txt(tr("エラー"), size = Size.XS, color = C.danger, lines = 1)
        } else {
            Quiet(tr("最終返信"), lines = 1)
            Txt(kept?.text("time").orEmpty(), size = Size.XS, color = C.mutedText, mono = true, lines = 1)
        }
    }
}

@Composable
private fun SideBar(title: String, back: () -> Unit) = Snug {
    Row(
        Modifier.fillMaxWidth().height(BAR).bottomLine().padding(horizontal = s(2)),
        Arrangement.spacedBy(s(.5f)), Alignment.CenterVertically,
    ) {
        Btn(icon = "arrow-left", fill = Fill.Ghost, size = Big.S, tip = tr("チャットに戻る"), run = back)
        Txt(title, Modifier.weight(1f).padding(start = s(1)), lines = 1)
        Orb("x", tr("閉じる"), tag = "side-close", run = back)
    }
}

@Composable
private fun Middle(modifier: Modifier, gap: Dp, content: @Composable () -> Unit) = Layout(content, modifier) { items, limits ->
    val (left, middle, right) = items.map { it.measure(limits.copy(minWidth = 0, minHeight = 0)) }
    val room = gap.roundToPx()
    val last = limits.maxWidth - right.width
    val at = maxOf(left.width + room, minOf((limits.maxWidth - middle.width) / 2, last - room - middle.width))
    layout(limits.maxWidth, limits.maxHeight) {
        for ((item, x) in listOf(left to 0, middle to at, right to last)) item.place(x, (limits.maxHeight - item.height) / 2)
    }
}

@Composable
private fun ChatBar(m: Mobile, window: Window, talk: Talk, bot: JSONObject, list: () -> Unit) = BoxWithConstraints(
    Modifier.fillMaxWidth().height(BAR).bottomLine().padding(horizontal = s(2)),
) {
    val layers = LocalLayers.current
    val warned = m.base.obj("jobs").optBoolean("auto")
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val side = orbThatFits(maxWidth, if (warned) 4 else 3, u(38) + s(1.5f) + rem(.75f), ORB)
    CompositionLocalProvider(LocalOrb provides side) {
        Middle(Modifier.fillMaxSize(), u(4)) {
            Orb("history", tr("会話の一覧"), run = list)
            Row(
                Modifier.keep { bounds = it }.press("bot-pill", tr("bot を選ぶ"), base = C.secondary, active = C.pressed, corner = 99.dp) { layers.menu(bounds, if (talk.gone) m.nextBots(talk) else m.botMenu(window, bot), Corner.TopCenter) }
                    .height(side).edge(1.dp, C.border, CircleShape).padding(start = u(4), end = u(10)),
                Arrangement.spacedBy(s(1.5f)), Alignment.CenterVertically,
            ) {
                Face(talk.face(bot), u(24), busy = talk.running)
                Icon("chevron-down", size = rem(.75f), tint = C.mutedText)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(u(4)), verticalAlignment = Alignment.CenterVertically) {
                if (warned) Orb("zap", tr("オート実行"), C.warning.copy(alpha = .16f), C.warning.copy(alpha = .4f), C.warning, tag = "auto") { talk.page = "settings" }
                Orb("message-square-plus", tr("新しいチャット")) { m.startChat(talk.bot) }
                Orb("ellipsis", tr("メニュー"), tag = "chat-menu", place = { at ->
                    layers.menu(at, listOf(
                        Choice(tr("設定"), "settings") { talk.page = "settings" },
                        Choice(tr("シェルを開く"), "terminal") { window.go(Place("terminal")) },
                        Choice(tr("新しいタブで開く"), "app-window") { m.addWindow(Place("bot", talk.bot, talk.id)) },
                        Choice(tr("AI の実行履歴"), "list-todo") { talk.page = "runs" },
                    ), Corner.TopRight)
                })
            }
        }
    }
}

private fun Mobile.nextBots(talk: Talk): List<Choice> = shell.rows("bots").map { row ->
    Choice(row.text("name"), checked = false, kind = if (row.optBoolean("main")) "main" else "", face = JSONObject(row.toString()).put("main", false)) { chooseBot(talk, row.text("id")) }
}

private fun Mobile.botMenu(window: Window, bot: JSONObject): List<Choice> = shell.rows("bots").map { row ->
    Choice(row.text("name"), checked = row.text("id") == bot.text("id"), kind = if (row.optBoolean("main")) "main" else "", face = JSONObject(row.toString()).put("main", false)) {
        window.go(Place("bot", row.text("id")))
    }
} + listOf(
    Choice(kind = "line"),
    Choice(tr("bot を追加"), "plus") {
        act("new_bot") {
            naming = it.text("id")
            window.go(Place("bot", it.text("id")))
        }
    },
    Choice(tr("bot を編集"), "square-pen") { talk(bot.text("id"), window).page = "bot" },
)

@Composable
fun ChatsPage(m: Mobile, window: Window) = Box(Modifier.fillMaxSize().background(glass(C.background))) { Chats(m, window) { } }

@Composable
private fun Chats(m: Mobile, window: Window, close: () -> Unit) {
    var find by remember { mutableStateOf("") }
    val shown = view(m, screen("chats", "q" to find)) ?: return
    val here = window.place
    val own = if (here.kind == "bot") m.bot(here.id)?.text("id") else null
    val talk = own?.let { m.talk(it, window) }
    Column(Modifier.fillMaxSize().clearOfKeys().testTag("chats")) {
        Line(Modifier.padding(horizontal = s(2)).padding(top = s(2)), s(1)) {
            Finder(find, { find = it }, tr("会話を検索"), Modifier.weight(1f).clip(RoundedCornerShape(Round.md)).background(C.secondary))
            Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = tr("bot を追加")) {
                close()
                m.act("new_bot") {
                    m.naming = it.text("id")
                    window.go(Place("bot", it.text("id")))
                }
            }
        }
        Wrap(Modifier.padding(horizontal = s(2)).padding(top = s(2)), s(1)) {
            for (bot in shown.rows("bots")) {
                val id = bot.text("id")
                Column(
                    Modifier.width(u(58)).press("chats-bot:$id", base = if (id == own) C.muted else Color.Transparent, active = C.pressed, corner = Round.md) {
                        close()
                        window.go(Place("bot", id))
                    }.padding(vertical = s(1.5f)),
                    Arrangement.spacedBy(s(1)), Alignment.CenterHorizontally,
                ) {
                    Face(bot, u(40), busy = m.talks.values.any { it.bot == id && it.running })
                    Txt(bot.text("name"), Modifier.padding(horizontal = s(.5f)), Size.XS, lines = 1)
                }
            }
        }
        val rows = shown.rows("rows")
        val scroll = rememberLazyListState()
        LazyColumn(Modifier.weight(1f).fadingBar(scroll), scroll, PaddingValues(s(2)), verticalArrangement = Arrangement.spacedBy(s(1))) {
            if (rows.isEmpty()) item { Txt(shown.text("empty"), Modifier.fillMaxWidth().padding(top = s(10)), color = C.mutedText, align = androidx.compose.ui.text.style.TextAlign.Center) }
            items(rows, key = { it.text("id") }) { row ->
                val id = row.text("id")
                val bot = row.obj("bot")
                val busy = m.talks.values.any { it.id == id && it.running }
                Row(
                    Modifier.fillMaxWidth().press("chat:$id", base = if (talk?.id == id) C.muted else Color.Transparent, active = C.pressed, corner = Round.md) {
                        close()
                        m.openChat(bot.text("id"), id)
                    }.heightIn(min = u(48)).padding(horizontal = s(2)),
                    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
                ) {
                    Face(bot.with("main" to false), u(28), busy = busy, round = false)
                    Column(Modifier.weight(1f)) {
                        Ends(s(2), { Txt(row.text("title"), it, lines = 1) }) {
                            if (busy) Spinner(rem(.75f)) else Quiet(row.text("time"), lines = 1)
                        }
                        if (row.text("preview").isNotEmpty()) Quiet(row.text("preview"), lines = 1)
                    }
                    Btn(icon = "trash", fill = Fill.Ghost, size = Big.XS, tip = tr("会話を消す"), tag = "chat-delete:$id", enabled = !busy) { m.deleteChat(row) }
                }
            }
            foot()
        }
    }
}

@Composable
private fun Runs(m: Mobile, modifier: Modifier) {
    val rows = view(m, screen("runs"))?.rows("rows") ?: return
    val scroll = rememberLazyListState()
    LazyColumn(modifier.fillMaxWidth().clearOfKeys().fadingBar(scroll), scroll, PaddingValues(s(2)), verticalArrangement = Arrangement.spacedBy(s(1))) {
        if (rows.isEmpty()) item { Txt(tr("実行はまだありません"), Modifier.fillMaxWidth().padding(top = s(10)), color = C.mutedText, align = androidx.compose.ui.text.style.TextAlign.Center) }
        items(rows, key = { it.text("id") }) { row -> Column(Modifier.fillMaxWidth()) { Run(m, row, false) } }
        foot()
    }
}

private fun bubble(look: JSONObject?, fill: Color, text: Color): Triple<Color, Color, Color?> =
    if (look == null) Triple(fill, text, null)
    else Triple(hexOver(look.text("fill")), hex(look.text("text")), look.text("border").takeIf { it.isNotEmpty() }?.let(::hex))

private fun hexOver(text: String) = hex(text.take(7)).copy(alpha = text.drop(7).toIntOrNull(16)?.div(255f) ?: 1f)

@Composable
private fun Conversation(m: Mobile, window: Window, talk: Talk, bot: JSONObject, modifier: Modifier) {
    val form = talk.form
    val look = form?.optJSONObject("look")
    val shade = look?.optJSONObject("halo")?.takeIf { it.optDouble("alpha") > 0 }
    val unread = form?.optBoolean("unread") == true
    LaunchedEffect(talk.id, unread) { if (unread) m.act("read_chat", "id" to talk.id) }
    Box(modifier.fillMaxWidth()) {
            if (look != null) Scene(look, Modifier.fillMaxSize())
            val ink = look?.text("ink").orEmpty()
            val halo = shade?.let { halo(tint(it.text("color"), C.background).copy(alpha = it.optDouble("alpha").toFloat()), it.optDouble("width"), it.optDouble("blur")) }
            CompositionLocalProvider(LocalInk provides if (ink.isEmpty()) C.foreground else hex(ink), LocalHalo provides halo) {
                Column(Modifier.fillMaxSize().foot()) {
                    if (talk.fault.isNotEmpty()) Failed(talk.fault) { talk.fault = "" }
                    History(m, window, talk, bot, Modifier.weight(1f))
                    if (talk.thread == null) Tray(m, talk, bot)
                    if (talk.gone) BotGone(m, talk)
                    if (m.writes) TutorialTalk(m, talk)
                    if (m.writes || talk.running) Talkbox(m, talk, bot)
                }
            }
    }
}

@Composable
private fun BotGone(m: Mobile, talk: Talk) = CompositionLocalProvider(LocalInk provides C.foreground, LocalHalo provides null) {
    val layers = LocalLayers.current
    Line(
        Modifier.fillMaxWidth().padding(horizontal = s(3)).padding(top = s(1)).clip(RoundedCornerShape(Round.md)).background(C.background).background(C.danger.copy(alpha = .12f))
            .padding(start = s(3), end = s(1), top = s(1), bottom = s(1)).testTag("bot-gone"),
    ) {
        Txt(talk.form?.obj("face")?.text("name").orEmpty(), Modifier.weight(1f), Size.XS, C.danger)
        if (m.writes) Plain(tr("bot を選ぶ"), tag = "bot-again", enabled = !talk.running, more = true) { layers.menu(it, m.nextBots(talk), Corner.BottomLeft) }
    }
}

@Composable
private fun Tray(m: Mobile, talk: Talk, bot: JSONObject) {
    val own = bot.text("id")
    val far = if (m.mirrored) m.far.optJSONObject("autos") else null
    val main = bot.optBoolean("main")
    val running = if (!main) emptyList() else if (m.mirrored) far?.rows("autos").orEmpty() else m.autos.values.toList()
    val failed = if (main) view(m, screen("runs"))?.rows("rows").orEmpty().filter { it.optBoolean("failed") && !it.optBoolean("seen") }.take(3) else emptyList()
    val apart = far?.rows("apart")?.filter { it.text("bot") == own }
        ?: m.talks.values.filter { it.thread != null && it.running && it.bot == own }.map { json("chat" to it.id, "title" to tr("並列: {text}", "text" to it.sent.lineSequence().first())) }
    if (running.isEmpty() && failed.isEmpty() && apart.isEmpty()) return
    CompositionLocalProvider(LocalInk provides C.foreground, LocalHalo provides null) {
        Column(Modifier.fillMaxWidth().padding(horizontal = s(3)).padding(bottom = s(2)).testTag("tray"), Arrangement.spacedBy(s(1))) {
            for (row in running) {
                val task = row.text("task")
                Line(tray(C.muted).press("running", enabled = task.isNotEmpty(), corner = Round.md) { m.window.task = task }.heightIn(min = s(7)).padding(horizontal = s(2))) {
                    Spinner(rem(.875f))
                    Face(bot, u(16), busy = true)
                    Quiet(row.text("title"), Modifier.weight(1f), lines = 1)
                }
            }
            for (row in apart) Apart(m, row) {
                val branch = m.talks.values.firstOrNull { it.id == row.text("chat") }?.thread
                if (branch?.chat == talk.id) talk.branch = branch else if (branch != null) m.openChat(own, branch.chat) else m.openChat(row.text("worker").ifEmpty { own }, row.text("chat"))
            }
            for (row in failed) Column(tray(C.danger.copy(alpha = .12f)).testTag("run-failed")) { Run(m, row, true) }
        }
    }
}

@Composable
private fun tray(fill: Color) = Modifier.fillMaxWidth().clip(RoundedCornerShape(Round.md)).background(fill)

@Composable
private fun Apart(m: Mobile, row: JSONObject, open: () -> Unit) {
    val chat = row.text("chat")
    val done = row.optBoolean("done")
    val failed = row.optBoolean("failed")
    Line(tray(if (failed) C.danger.copy(alpha = .12f) else C.muted).padding(horizontal = s(2)).heightIn(min = s(7))) {
        Line(Modifier.weight(1f).tap(tag = "apart:$chat", run = open)) {
            if (done) Icon(if (failed) "circle-x" else "circle-check", size = s(3.5f), tint = if (failed) C.danger else C.success) else Spinner(rem(.875f))
            Column(Modifier.weight(1f)) {
                Quiet(row.text("title"), lines = 1)
                if (done && failed) Txt(row.text("reason"), size = Size.XS, color = C.danger)
            }
        }
        Btn(icon = "x", fill = Fill.Ghost, size = Big.XS, tip = if (done) tr("表示を消す") else tr("停止"), tag = "apart-close:$chat") {
            if (m.mirrored) m.run { m.send(native("let_go", "id" to chat)) }
            else m.talks.values.firstOrNull { it.id == chat && it.running }?.stop()
        }
    }
}

@Composable
internal fun Run(m: Mobile, row: JSONObject, small: Boolean) {
    val id = row.text("id")
    val task = row.text("task")
    val failed = row.optBoolean("failed")
    val size = if (small) Size.XS else Size.SM
    var open by remember(id) { mutableStateOf(false) }
    val repeated = open && row.text("detail").startsWith(row.text("reason"))
    Line(Modifier.fillMaxWidth().heightIn(min = if (small) s(7) else s(10)).padding(horizontal = s(2), vertical = s(1))) {
        Line(Modifier.weight(1f).folds(open).tap(tag = "run:$id") { open = !open }) {
            Icon(if (failed) "circle-x" else "circle-check", size = if (small) s(3.5f) else s(4), tint = if (failed) C.danger else C.success)
            Column(Modifier.weight(1f)) {
                Line(Modifier.fillMaxWidth(), s(2)) {
                    Txt(row.text("title"), Modifier.weight(1f), size = size, lines = 1)
                    if (!small && !Look.big) Quiet(row.text("time"), lines = 1)
                }
                if (failed && !repeated) Txt(row.text("reason"), size = size, color = C.danger)
                if (!small && Look.big) Quiet(row.text("time"), lines = 1)
            }
            if (small) Icon(if (open) "chevron-down" else "chevron-right", size = s(3.5f), tint = C.mutedText)
        }
        if (failed) Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.XS, tip = tr("もう一度実行"), tag = "run-again:$id") { m.again(id) }
        if (task.isNotEmpty()) Btn(icon = "list-todo", fill = Fill.Ghost, size = Big.XS, tip = tr("タスクを開く"), tag = "run-task:$id") { m.window.task = task }
        if (small) Btn(icon = "x", fill = Fill.Ghost, size = Big.XS, tip = tr("表示を消す"), tag = "run-close:$id") { m.forgive(id) }
    }
    Unfold(open) { Column(Modifier.fillMaxWidth().padding(horizontal = s(3)).padding(bottom = s(2)).testTag("run-lines"), Arrangement.spacedBy(s(1))) {
        for (line in row.rows("lines")) Txt(line.text("text"), size = Size.XS, color = when (line.text("look")) { "danger" -> C.danger; "quiet" -> C.mutedText; else -> C.foreground })
        val detail = row.text("detail")
        if (detail.isNotEmpty()) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1))) {
            Txt(detail, Modifier.weight(1f).clip(RoundedCornerShape(Round.md)).background(C.muted).padding(s(2)), Size.XS, C.mutedText, mono = true)
            Btn(icon = "copy", fill = Fill.Ghost, size = Big.XS, tip = tr("コピー"), tag = "run-copy:$id") { m.copy(detail) }
        }
    } }
}

@Composable
private fun Failed(text: String, close: () -> Unit) = Row(
    Modifier.fillMaxWidth().background(C.danger).testTag("fault").padding(start = s(3)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    Txt(text, Modifier.weight(1f), Size.XS, C.dangerText)
    Box(Modifier.size(TOUCH).press("fault-close", tr("閉じる"), active = C.dangerPressed, corner = Round.md, run = close), contentAlignment = Alignment.Center) { Icon("x", size = grip(s(3)), tint = C.dangerText) }
}

@Composable
private fun History(m: Mobile, window: Window, talk: Talk, bot: JSONObject, modifier: Modifier) {
    val rows = talk.history
    val stamp = if (talk.sent.isEmpty()) "" else talk.stamp
    val extra = (if (stamp.isNotEmpty()) 1 else 0) + (if (talk.sentFiles.isNotEmpty()) 1 else 0) + (if (talk.sent.isNotEmpty()) 1 else 0) + (if (talk.working) 1 else 0) +
        (if (talk.steps.isNotEmpty()) 1 else 0) + (if (talk.asker != null) 1 else 0) + (if (talk.writing.isNotEmpty()) 1 else 0) + talk.rows.size + talk.later.size
    val root = if (talk.thread == null) "" else talk.form?.text("root").orEmpty().takeIf { root -> rows.firstOrNull { it.text("kind") == "me" }?.text("text") != root }.orEmpty()
    val head = if (root.isEmpty()) 0 else 1
    val opening = @Composable {
        Box(Modifier.fillMaxWidth().border(1.dp, C.border, RoundedCornerShape(Round.lg)).padding(horizontal = s(3), vertical = s(2)).testTag("thread-root")) { Txt(root) }
    }
    val scroll = rememberLazyListState()
    val spot = remember { Perch(m, scroll) }
    val key = listOf(talk.id, talk.working, rows.size + extra, talk.steps.size, talk.reacted.size + (rows.lastOrNull()?.rows("reactions")?.size ?: 0))
    if (rows.size + extra > 0) SideEffect { spot.stand(talk.id, talk.running, head + rows.size + extra) }
    LaunchedEffect(key) { if (rows.size + extra > 0) spot.follow(talk.id, talk.running, talk.working, talk.later.size) else spot.leave() }
    LaunchedEffect(spot) { spot.watch() }
    LaunchedEffect(spot) { spot.pin() }
    LaunchedEffect(talk.editing) {
        delay(400)
        val of = talk.editing ?: return@LaunchedEffect
        val at = rows.indexOfFirst { it.text("kind") == "me" && of.same(talk.of(it)) }
        if (at >= 0 && scroll.layoutInfo.visibleItemsInfo.none { it.index == head + at && it.offset >= 0 && it.offset + it.size <= scroll.layoutInfo.viewportEndOffset }) scroll.scrollToItem(head + at)
    }
    if (talk.form != null && rows.isEmpty() && extra == 0) return Column(modifier.fillMaxWidth()) {
        if (head > 0) Box(Modifier.padding(start = s(3), top = s(3), end = s(3))) { opening() }
        Blank(m, talk, bot, Modifier.weight(1f))
    }
    val sides = talk.form?.optJSONObject("bubbles")?.obj(if (Look.dark) "dark" else "light")
    val mine = bubble(sides?.optJSONObject("me"), C.primary, C.primaryText)
    val theirs = bubble(sides?.optJSONObject("bot"), glass(C.secondary), C.foreground)
    Box(modifier.fillMaxWidth()) {
    LazyColumn(Modifier.fillMaxSize().fadingBar(scroll).testTag("history"), scroll, PaddingValues(start = s(3), top = s(3), end = s(3), bottom = s(1)), verticalArrangement = Arrangement.spacedBy(s(2))) {
        if (head > 0) item(key = "root") { opening() }
        itemsIndexed(rows, key = { index, _ -> index }, contentType = { index, row -> if (row.text("kind") == "tools") "fold:$index" else null }) { index, row ->
            when (row.text("kind")) {
                "time" -> Muted(row.text("text"), Modifier.fillMaxWidth().padding(top = s(2)), mono = true)
                "note" -> Noted(row.text("text"), talk.takeIf { row.optBoolean("again") && m.writes && !talk.running }, m)
                "tools" -> Tools(talk, row, HeadSeat(scroll, "fold:$index"))
                "me" -> if (talk.editing?.same(talk.of(row)) == true) Rewriting(talk, row) else Said(m, row, mine, true, talk)
                in TURNS -> Turned(m, window, talk, bot, row, theirs)
                else -> Said(m, row, theirs, false, talk)
            }
        }
        if (stamp.isNotEmpty()) item { Muted(stamp, Modifier.fillMaxWidth().padding(top = s(2)), mono = true) }
        if (talk.sentFiles.isNotEmpty()) item { SentFiles(m, talk, null, talk.sentFiles) }
        if (talk.sent.isNotEmpty()) item { Said(m, json("text" to talk.sent, "reactions" to talk.reacted.map { mapOf("emoji" to it, "who" to bot.text("name")) }), mine, true) }
        if (talk.rows.isEmpty()) {
            if (talk.steps.isNotEmpty()) item(contentType = "fold") { Steps(talk.steps, HeadSeat(scroll, "fold")) }
            if (talk.writing.isNotEmpty()) item(key = "writing") { Writing(m, talk.writing, theirs) }
        }
        talk.rows.forEachIndexed { index, row -> item(contentType = "fold:now$index") {
            when (row.text("kind")) {
                "me" -> Followed(m, talk, row, row.optJSONObject("wait"), mine)
                "steps" -> Steps(row.rows("steps"), HeadSeat(scroll, "fold:now$index"))
                "note" -> Noted(row.text("text"), null, m)
                else -> Writing(m, row.text("text"), theirs)
            }
        } }
        for (one in talk.later.toList()) item(key = one.mark) { Followed(m, talk, json("text" to one.text, "files" to one.files), json("icon" to "clock", "text" to tr("送信待ち")), mine) }
        talk.asker?.let { asker -> asker.asks?.let { asks -> item { PcAsk(asker, asks) } } }
        item(key = "working") {
            var doing by remember { mutableStateOf("") }
            if (talk.working) doing = talk.doing.ifEmpty { tr("考え中") }
            val time = Look.span(200)
            AnimatedVisibility(talk.working, enter = EnterTransition.None, exit = shrinkVertically(tween(time, easing = Quint), Alignment.Top) + fadeOut(tween(time, easing = Quint))) {
                Line(Modifier.padding(start = s(1), top = s(1), end = s(1), bottom = s(3)), s(3)) {
                    Face(bot, u(24), busy = true)
                    Shimmer(doing)
                    Elapsed(talk.since)
                }
            }
        }
    }
    AnimatedVisibility(spot.away, Modifier.align(Alignment.BottomCenter).padding(bottom = s(3)), fadeIn(), fadeOut()) {
        Orb("arrow-down", tr("一番下へ"), fill = C.background, tag = "to-bottom") { m.scope.launch { spot.end() } }
    }
    }
}

@Composable
private fun Rewriting(talk: Talk, row: JSONObject) = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1)), Alignment.End) {
    var text by remember { mutableStateOf(row.text("text")) }
    val focus = remember { FocusRequester() }
    val shape = RoundedCornerShape(CURVE)
    LaunchedEffect(Unit) { focus.requestFocus() }
    Box(Modifier.fillMaxWidth(.85f).clip(shape).background(C.background).border(1.dp, C.primary, shape).padding(horizontal = s(4), vertical = s(2))) {
        Entry(text, { text = it }, Modifier.fillMaxWidth(), tip = tr("発言"), tag = "rewrite", focus = focus, most = Int.MAX_VALUE, bare = true)
    }
    Row(horizontalArrangement = Arrangement.spacedBy(s(1))) {
        Orb("x", tr("キャンセル", "edit"), tag = "rewrite-cancel") { talk.editing = null }
        Orb("check", tr("書き直す"), fill = C.primary, line = null, tint = C.primaryText, enabled = text.isNotBlank(), tag = "rewrite-done") { talk.rewrite(talk.of(row), text) }
    }
}

@Composable
private fun Noted(text: String, again: Talk?, m: Mobile) = Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
    val layers = LocalLayers.current
    Row(
        Modifier.fillMaxWidth(.9f).wrapContentWidth().clip(RoundedCornerShape(Round.lg)).background(glass(C.background)).edge(1.dp, C.border, RoundedCornerShape(Round.lg))
            .padding(start = s(3), end = if (again == null) s(3) else s(1), top = s(1), bottom = s(1)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Box(Modifier.weight(1f, fill = false)) { Quiet(text) }
        if (again != null) {
            Box(Modifier.width(1.dp).height(u(16)).background(C.border))
            Line(gap = 0.dp) {
                NotedKey("refresh-cw", tr("もう一度"), "again") { again.again() }
                NotedKey("arrow-left-right", tr("別のサービスで"), "again-else") { resendElsewhere(m, layers, again) }
            }
        }
    }
}

@Composable
private fun NotedKey(icon: String, tip: String, tag: String, run: () -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val layers = LocalLayers.current
    Box(Modifier.size(u(32)).keep { bounds = it }.press(tag, tip, true, Color.Transparent, C.pressed, 99.dp, { layers.tip(tip, bounds) }, "", run = run), Alignment.Center) {
        Icon(icon, size = grip(rem(1)), tint = C.primary)
    }
}

fun resendElsewhere(m: Mobile, layers: Layers, talk: Talk) = layers.sheet { layer -> ModelSheet(m, talk, resends = true) { layers.close(layer) } }

@Composable
private fun Followed(m: Mobile, talk: Talk, row: JSONObject, wait: JSONObject?, look: Triple<Color, Color, Color?>) = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1))) {
    val files = row.rows("files")
    if (files.isNotEmpty()) SentFiles(m, talk, null, files)
    if (row.text("text").isNotEmpty()) Said(m, row, look, true)
    if (wait != null) Waiting(talk, row, wait)
}

@Composable
private fun Waiting(talk: Talk, row: JSONObject, wait: JSONObject) {
    Row(Modifier.fillMaxWidth().testTag("waiting"), Arrangement.spacedBy(s(1), Alignment.End), Alignment.CenterVertically) {
        if (wait.text("icon").isEmpty()) Shimmer(wait.text("text")) else {
            val open = if (!wait.has("thread")) Modifier else Modifier.press("waiting-thread", tr("スレッドを開く"), active = C.pressed, corner = Round.md) { talk.branch = talk.branchAt(wait.optInt("thread")) }
            Row(open.weight(1f, fill = false).heightIn(min = u(28)).padding(horizontal = s(1)), Arrangement.spacedBy(s(1)), Alignment.CenterVertically) {
                Icon(wait.text("icon"), size = s(3.5f), tint = C.mutedText)
                Quiet(wait.text("text"), Modifier.weight(1f, fill = false), lines = 1)
            }
        }
        for (act in wait.rows("acts")) Orb(act.text("icon"), act.text("name"), tag = "waiting-" + act.text("id")) { talk.waiting(row, act.text("id")) }
    }
}

@Composable
private fun Muted(text: String, modifier: Modifier = Modifier, mono: Boolean = false) {
    val own = LocalInk.current
    Txt(
        text, modifier, Size.XS, if (own == C.foreground) C.mutedText else own.copy(alpha = .75f), mono = mono,
        align = androidx.compose.ui.text.style.TextAlign.Center,
    )
}

private fun unsaved(text: String) = JSONObject(Main.call("", json("prose" to text).toString())).rows("blocks")

private fun Mobile.selectable(text: String) = layers.dialog(tr("本文")) {
    SelectionContainer(Modifier.fillMaxWidth().testTag("selectable")) { Txt(text) }
}

@Composable
private fun Said(m: Mobile, row: JSONObject, look: Triple<Color, Color, Color?>, mine: Boolean, talk: Talk? = null) {
    val (fill, text, line) = look
    val layers = LocalLayers.current
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val shape = RoundedCornerShape(CURVE)
    val body = row.text("text")
    val react = talk?.takeIf { row.has("at") }?.let { talk -> { emoji: String -> talk.react(talk.of(row), emoji) } }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1))) {
        if (row.text("from").isNotEmpty()) Muted(row.text("from"), Modifier.align(Alignment.End).padding(horizontal = s(1)))
        BoxWithConstraints(Modifier.fillMaxWidth(), contentAlignment = if (mine) Alignment.CenterEnd else Alignment.CenterStart) {
            val wide = if (mine) Modifier.widthIn(max = maxWidth * .85f) else Modifier.fillMaxWidth()
            Column(
                wide.keep { bounds = it }.clip(shape).background(fill).then(line?.let { Modifier.border(1.dp, it, shape) } ?: Modifier)
                    .tap(tag = if (mine) "said-me" else "said-bot", hold = {
                        val add = react?.takeIf { m.writes }?.let { react ->
                            Choice(tr("リアクションを付ける"), "face-slightly-smiling-plus") {
                                layers.popup(bounds, Corner.Free) { layer ->
                                    ReactionPick(m) {
                                        layers.close(layer)
                                        react(it)
                                    }
                                }
                            }
                        }
                        val edit = talk?.takeIf { mine && m.writes && row.has("at") && row.text("from").isEmpty() }?.let { talk ->
                            Choice(tr("編集"), "pencil") { talk.editing = talk.of(row) }
                        }
                        layers.menu(bounds, listOfNotNull(
                            add,
                            edit,
                            talk?.takeIf { row.has("at") && it.thread == null }?.let { Choice(tr("スレッド"), "messages-square") { it.branch = it.of(row) } },
                            Choice(if (mine) tr("発言をコピー") else tr("回答をコピー"), "copy") { m.copy(body) },
                            Choice(tr("一部を選択"), "text-cursor") { m.selectable(body) },
                        ), Corner.Free)
                    }) {}.padding(horizontal = s(4), vertical = s(if (mine) 2 else 3)),
            ) {
                CompositionLocalProvider(LocalInk provides text, LocalHalo provides null, LocalCoated provides mine) {
                    val blocks = if (row.has("prose") || !mine) row.rows("prose") else remember(body) { unsaved(body) }
                    if (blocks.isEmpty()) Txt(body) else Prose(m, blocks, color = text, wide = !mine)
                }
            }
        }
        if (row.optBoolean("edited")) Muted(tr("（編集済み）"), Modifier.align(Alignment.End))
        if (talk != null) row.optJSONObject("wait")?.let { Waiting(talk, row, it) }
        val chips = row.rows("reactions")
        if (chips.isNotEmpty()) CompositionLocalProvider(LocalInk provides C.foreground, LocalHalo provides null) {
            Wrap(Modifier.fillMaxWidth(), s(1), end = mine) { for (chip in chips) Reacted(chip) { react?.invoke(chip.text("emoji")) } }
        }
        if (talk != null && talk.thread == null && row.has("at")) CompositionLocalProvider(LocalInk provides C.foreground, LocalHalo provides null) {
            Mark(m, talk, row, Modifier.align(if (mine) Alignment.End else Alignment.Start))
        }
    }
}

@Composable
private fun Reacted(chip: JSONObject, run: () -> Unit) {
    val layers = LocalLayers.current
    val mine = chip.optBoolean("mine")
    val who = chip.text("who")
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        Modifier.keep { bounds = it }.heightIn(min = u(28))
            .press("reaction:${chip.text("emoji")}", "${chip.text("emoji")} $who", base = if (mine) C.primary.copy(alpha = .14f).compositeOver(C.background) else C.secondary, active = C.pressed, corner = 99.dp, hold = { layers.tip(who, bounds) }, more = "", run = run)
            .edge(1.dp, if (mine) C.primary else C.border, CircleShape).padding(horizontal = s(2)),
        Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
    ) {
        Txt(chip.text("emoji"), lines = 1)
        if (chip.optBoolean("both")) Txt("2", size = Size.XS, color = C.mutedText, lines = 1)
    }
}

@Composable
private fun ReactionPick(m: Mobile, pick: (String) -> Unit) {
    var find by remember { mutableStateOf("") }
    val groups = view(m, screen("reactions", "q" to find))?.rows("groups")
    Picker(find, { find = it }) {
        for (group in groups.orEmpty()) {
            if (group.text("name").isNotEmpty()) Heading(group.text("name"))
            for (row in group.strings("rows").chunked(7)) Row(Modifier.fillMaxWidth()) {
                for (emoji in row) Box(
                    Modifier.weight(1f).heightIn(min = u(38)).press("react:$emoji", emoji, active = C.pressed, corner = Round.md) { pick(emoji) },
                    contentAlignment = Alignment.Center,
                ) { Txt(emoji, size = Size.LG, lines = 1) }
                repeat(7 - row.size) { Box(Modifier.weight(1f)) }
            }
        }
        if (groups != null && groups.all { it.strings("rows").isEmpty() }) Quiet(tr("見つかりません"), Modifier.padding(s(2)), Size.SM)
    }
}

@Composable
private fun Writing(m: Mobile, text: String, look: Triple<Color, Color, Color?>) {
    var row by remember { mutableStateOf(json("text" to text)) }
    LaunchedEffect(text) {
        val shown = try { m.read(screen("prose", "text" to text)) } catch (_: IllegalStateException) { return@LaunchedEffect }
        row = json("text" to text, "prose" to shown.optJSONArray("blocks"))
    }
    Said(m, row, look, false)
}

private class HeadSeat(val scroll: LazyListState, val type: String) {
    var head = 0

    fun lift(gap: Int): Int {
        scroll.firstVisibleItemScrollOffset
        val laid = scroll.layoutInfo
        val card = laid.visibleItemsInfo.firstOrNull { it.contentType == type } ?: return 0
        return Stick.lift(card.offset - laid.viewportStartOffset, card.size, head, gap)
    }
}

private fun Modifier.stuck(seat: HeadSeat) = zIndex(1f)
    .offset { IntOffset(0, seat.lift(s(1).roundToPx())) }
    .onSizeChanged { seat.head = it.height }
    .drawBehind {
        drawRect(C.background)
        if (seat.lift(s(1).roundToPx()) > 0) drawRect(C.border, Offset(0f, size.height - 1.dp.toPx()), androidx.compose.ui.geometry.Size(size.width, 1.dp.toPx()))
    }

@Composable
private fun folding(seat: HeadSeat, open: () -> Boolean, toggle: () -> Unit): () -> Unit {
    val scope = rememberCoroutineScope()
    val gap = with(LocalDensity.current) { s(1).roundToPx() }
    return {
        val up = if (open()) seat.lift(gap) else 0
        if (up > 0) scope.launch { seat.scroll.scrollBy(-up.toFloat()) }
        toggle()
    }
}

@Composable
private fun Tools(talk: Talk, row: JSONObject, seat: HeadSeat) {
    val at = row.optInt("at")
    val open = at in talk.opened
    val last = at == talk.history.lastOrNull { it.text("kind") == "tools" }?.optInt("at")
    val rows = row.rows("rows")
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val menu = stepMenu({ bounds }, rows.joinToString("\n") { stepText(it.text("text"), it.text("detail")) }, rows.lastOrNull()?.let { stepText(it.text("text"), it.text("detail")) }.orEmpty())
    CompositionLocalProvider(LocalInk provides C.foreground, LocalHalo provides null) {
        Column(Modifier.fillMaxWidth().rise(Rise.Low, Round.md).panel(C.background, C.border, Round.md)) {
            Folded(
                Modifier.fillMaxWidth().stuck(seat).folds(open).keep { bounds = it }.press("tools:$at", active = C.accent, hold = menu, run = folding(seat, { at in talk.opened }) { if (at in talk.opened) talk.opened.remove(at) else talk.opened.add(at) }),
                open, false, row.optBoolean("failed"), row.text("text"), rows.lastOrNull()?.text("text").orEmpty(), row.text("time"),
            )
            Unfold(open) {
                Stack(Modifier.fillMaxWidth().topLine().padding(horizontal = s(2), vertical = s(1.5f)), s(1)) {
                    for (line in rows) StepLine(line.text("text"), line.text("state"), line.text("detail"))
                }
            }
        }
    }
}

@Composable
private fun Output(text: String) {
    val scroll = rememberScrollState()
    Box(Modifier.fillMaxWidth().heightIn(max = 220.dp).clip(RoundedCornerShape(Round.md)).background(C.muted).fadingBar(scroll).verticalScroll(scroll).padding(s(2))) {
        androidx.compose.foundation.text.selection.SelectionContainer { Txt(text, size = Size.XS, mono = true) }
    }
}

@Composable
private fun Folded(modifier: Modifier, open: Boolean, running: Boolean, failed: Boolean, title: String, last: String, time: String) =
    Row(modifier.padding(horizontal = s(2), vertical = s(1)), Arrangement.spacedBy(s(2)), Alignment.CenterVertically) {
        Icon(if (open) "chevron-down" else "chevron-right", size = s(3), tint = C.mutedText)
        if (running) Spinner(s(3)) else Icon("wrench", size = s(3), tint = if (failed) C.danger else C.mutedText)
        Txt(title, size = Size.XS, lines = 1)
        Quiet(last.lineSequence().first(), Modifier.weight(1f), lines = 1)
        if (time.isNotEmpty()) Txt(time, size = Size.XS, color = C.mutedText, mono = true, lines = 1)
    }

@Composable
private fun Steps(steps: List<JSONObject>, seat: HeadSeat) = CompositionLocalProvider(LocalInk provides C.foreground, LocalHalo provides null) {
    var open by rememberSaveable { mutableStateOf(false) }
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val menu = stepMenu({ bounds }, steps.joinToString("\n") { stepText(it.text("t"), it.text("d")) }, steps.lastOrNull()?.let { stepText(it.text("t"), it.text("d")) }.orEmpty())
    Column(Modifier.fillMaxWidth().rise(Rise.Low, Round.md).panel(C.background, C.border, Round.md).testTag("pc-steps")) {
        Folded(
            Modifier.fillMaxWidth().stuck(seat).folds(open).keep { bounds = it }.press("steps", active = C.accent, hold = menu, run = folding(seat, { open }) { open = !open }),
            open, steps.any { it.text("s") == "running" }, steps.any { it.text("s") == "failed" || it.text("s") == "denied" },
            tr("ツール {n} 件", "n" to steps.size), steps.lastOrNull()?.text("t").orEmpty(), "",
        )
        Unfold(open) {
            Stack(Modifier.fillMaxWidth().topLine().padding(horizontal = s(2), vertical = s(1.5f)).testTag("step-lines"), s(1)) {
                for (step in steps) StepLine(step.text("t"), step.text("s"), step.text("d"))
            }
        }
    }
}

@Composable
private fun PcAsk(talk: Talk, asks: JSONObject) = CompositionLocalProvider(LocalInk provides C.foreground, LocalHalo provides null) {
    Column(
        Modifier.fillMaxWidth().rise(Rise.Mid, Round.md).panel(C.background, C.primary, Round.md).padding(s(3)).testTag("pc-ask"),
        Arrangement.spacedBy(s(2)),
    ) {
        Line {
            val pc = asks.text("pc")
            if (pc.isNotEmpty()) Icon("monitor", size = rem(.875f), tint = C.mutedText)
            Txt(if (pc.isEmpty()) tr("実行の確認") else tr("{pc} で実行", "pc" to pc), Modifier.weight(1f), lines = 1)
        }
        Output(asks.text("text"))
        Wrap(Modifier.fillMaxWidth(), end = true) {
            Btn(tr("拒否"), fill = Fill.Ghost, size = Big.S, tag = "pc-deny", wraps = true) { talk.decide("deny") }
            Btn(tr("このチャットでは常に許可"), size = Big.S, tag = "pc-always", wraps = true) { talk.decide("always") }
            Btn(tr("許可"), fill = Fill.Primary, size = Big.S, tag = "pc-allow", wraps = true) { talk.decide("allow") }
        }
    }
}

@Composable
private fun Blank(m: Mobile, talk: Talk, bot: JSONObject, modifier: Modifier) = Column(
    modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(top = s(10), bottom = s(2)).padding(horizontal = s(3)), Arrangement.spacedBy(s(2)), Alignment.CenterHorizontally,
) {
    val id = bot.text("id")
    Column(verticalArrangement = Arrangement.spacedBy(s(1)), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.tap(tag = "bot-face", label = tr("アイコン")) { talk.page = "bot" }) { Face(bot, u(56)) }
        Box(Modifier.press("bot-name", active = C.accent, corner = Round.md) { m.naming = id }.heightIn(min = u(28)), contentAlignment = Alignment.Center) {
            Name(m, id, bot.text("name"), Modifier.widthIn(max = 240.dp)) { m.act("rename_bot", "id" to id, "text" to it) }
        }
    }
    val served = talk.served()
    if (!m.mirrored && served.config == null) when (served.kind) {
        "plan" -> if (m.plan.waiting) Btn(tr("ChatGPT で続ける"), size = Big.S, tag = "service-setup", busy = true) {} else Plain(tr("ChatGPT で続ける"), "log-in", tag = "service-setup") { m.plan.signIn() }
        "api" -> Plain(tr("API キーを設定"), "settings", tag = "service-setup") { talk.page = "settings" }
        "local", "custom" -> Plain(tr("サーバーを設定"), "server", tag = "service-setup") { talk.page = "settings" }
        else -> Plain(tr("エージェントを設定"), "settings", tag = "service-setup") { talk.page = "settings" }
    }
}

private fun copiedPictures(context: android.content.Context): List<android.net.Uri> {
    val clip = context.getSystemService(android.content.ClipboardManager::class.java).primaryClip ?: return emptyList()
    if (!clip.description.hasMimeType("image/*")) return emptyList()
    return List(clip.itemCount) { clip.getItemAt(it).uri }.filterNotNull()
}

@Composable
private fun Talkbox(m: Mobile, talk: Talk, bot: JSONObject) {
    val key = talk.draft
    var field by remember(key) { mutableStateOf(TextFieldValue(m.drafts[key]).let { it.copy(selection = TextRange(it.text.length)) }) }
    val kept = m.drafts[key]
    if (kept != field.text) field = TextFieldValue(kept, TextRange(kept.length))
    val put = { next: TextFieldValue ->
        val written = next.text != field.text
        field = next
        if (written) {
            m.drafts[key] = next.text
            talk.absorb(next.text)
        }
    }
    val files = rememberLauncherForActivityResult(OpenMultipleDocuments()) { talk.attach(it) }
    val photos = rememberLauncherForActivityResult(PickMultipleVisualMedia()) { talk.attach(it) }
    val layers = LocalLayers.current
    val context = androidx.compose.ui.platform.LocalContext.current
    var plus by remember { mutableStateOf(Rect.Zero) }
    val round = ORB / 2 + s(1)
    val shape = RoundedCornerShape(round)
    val off = m.mirrored && m.signal == "offline"
    val ready = (field.text.isNotBlank() || talk.about.isNotEmpty() || talk.files.isNotEmpty()) && talk.files.all { it.part != null } && talk.form != null && !talk.gone
    CompositionLocalProvider(LocalInk provides C.foreground, LocalHalo provides null) {
        Column(Modifier.fillMaxWidth().padding(horizontal = s(3)).padding(top = s(1), bottom = s(3))) {
            Column(
                Modifier.fillMaxWidth().rise(Rise.Mid, round).clip(shape).background(C.secondary).edge(1.dp, C.input, shape).padding(s(1)).testTag("talkbox"),
                Arrangement.spacedBy(s(1)),
            ) {
                if (talk.files.isNotEmpty()) Wrap(Modifier.padding(horizontal = s(1)).padding(top = s(1)).testTag("held"), s(1)) {
                    for (file in talk.files.toList()) HeldFile(m, talk, file) { talk.drop(file) }
                }
                if (talk.about.isNotEmpty()) Wrap(Modifier.padding(horizontal = s(1)).padding(top = s(1)), s(1)) {
                    for (task in talk.about) Line(Modifier.heightIn(min = TOUCH).clip(RoundedCornerShape(Round.md)).background(C.secondary).padding(start = s(2)), s(1)) {
                        Icon(task.text("icon"), size = s(3), tint = tint(task.text("tint"), C.foreground))
                        Txt(task.text("title"), Modifier.widthIn(max = 220.dp), Size.XS, lines = 1)
                        RemoveX(task.text("drop"), "drop:${task.text("url")}") { talk.drop(task) }
                    }
                }
                Calls(field, talk.form?.rows("calls").orEmpty(), put)
                Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.Bottom) {
                    Box(Modifier.keep { plus = it }) {
                        Orb("plus", tr("ファイルを添付"), Color.Transparent, null) {
                            val copied = copiedPictures(context)
                            layers.menu(plus, listOfNotNull(
                                Choice(tr("写真"), "image") { photos.launch(PickVisualMediaRequest(ImageOnly)) },
                                Choice(tr("ファイル"), "paperclip") { files.launch(arrayOf("*/*")) },
                                if (copied.isEmpty()) null else Choice(tr("画像を貼り付け"), "clipboard") { talk.attach(copied) },
                            ), Corner.BottomLeft)
                        }
                    }
                    Box(Modifier.weight(1f).heightIn(min = ORB, max = 180.dp), contentAlignment = Alignment.CenterStart) {
                        Field(field, put, Modifier.fillMaxWidth().padding(end = s(2.5f)), if (talk.gone) "" else tr("{name} に聞く", "name" to bot.text("name")), tag = "message", most = Int.MAX_VALUE, bare = true)
                    }
                    if (talk.running && !ready) Orb("square", tr("停止"), C.background, C.danger.copy(alpha = .4f), C.danger) { talk.stop() }
                    else if (off) Orb("refresh-cw-off", tr("オフライン"), C.background, enabled = ready, tag = "送信") { m.nudge() }
                    else Orb("arrow-up", tr("送信"), C.primary, null, C.primaryText, ready) { talk.send(field.text) }
                }
            }
            if (!off && !talk.gone) Pills(m, talk)
        }
    }
}

@Composable
private fun Caret(label: String, tag: String, tip: String, busy: Boolean = false, mark: Badged? = null, whole: Boolean = false, place: (Rect) -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        Modifier.keep { bounds = it }.press(tag, if (tip == label) label else "$tip: $label", active = C.pressed, corner = Round.md) { place(bounds) }.heightIn(min = TOUCH).widthIn(max = if (whole) Dp.Unspecified else 220.dp).padding(horizontal = s(1.5f)),
        Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
    ) {
        Txt(label, if (whole) Modifier else Modifier.weight(1f, fill = false), color = C.secondaryText, lines = 1, leading = 1.25f)
        if (mark != null) Mark(mark, roomy())
        if (busy) Spinner(rem(.875f)) else Icon("chevron-down", size = rem(.875f), tint = C.secondaryText.copy(alpha = C.secondaryText.alpha * .75f))
    }
}

@Composable
private fun Pills(m: Mobile, talk: Talk) = Row(Modifier.fillMaxWidth().padding(top = s(2.5f)), Arrangement.spacedBy(s(1.5f)), Alignment.CenterVertically) {
    val served = talk.served()
    val layers = LocalLayers.current
    val label = served.config?.let { m.modelName(it, served.model) } ?: served.name.ifEmpty { tr("サービス") }
    Box(Modifier.weight(1f, fill = false).horizontalScroll(rememberScrollState())) {
        Caret(label, "model", tr("モデル"), served.config?.let { m.listed(it)?.busy } ?: false, whole = true) {
            layers.sheet { layer -> ModelSheet(m, talk) { layers.close(layer) } }
        }
    }
    Meter(m, talk)
}

private enum class SheetPage { Main, Tuning, Service, Models }

@Composable
private fun ColumnScope.ModelSheet(m: Mobile, talk: Talk, resends: Boolean = false, close: () -> Unit) {
    val pick = { id: String ->
        close()
        talk.seat.model(id) { if (resends) talk.again() }
    }
    var page by remember { mutableStateOf(SheetPage.Main) }
    val served = talk.served()
    val tunedName = if (m.knobs(served).isEmpty()) tr("エフォート") else tr("モデルの設定")
    BackHandler(page != SheetPage.Main) { page = SheetPage.Main }
    LaunchedEffect(served.config?.endpoint) { served.config?.let { m.listModels(it, false) } }
    Box(Modifier.fillMaxWidth().padding(horizontal = s(4))) {
        Txt(when (page) {
            SheetPage.Tuning -> tunedName
            SheetPage.Service -> tr("サービス")
            else -> if (resends) tr("別のサービスで") else tr("モデル")
        }, Modifier.align(Alignment.Center).heads(), Size.LG, lines = 1)
        if (page == SheetPage.Main) Btn(icon = "x", size = Big.S, tip = tr("閉じる"), tag = "dialog-close", modifier = Modifier.align(Alignment.CenterStart)) { close() }
        else Btn(icon = "chevron-left", size = Big.S, tip = tr("戻る"), tag = "sheet-back", modifier = Modifier.align(Alignment.CenterStart)) { page = SheetPage.Main }
    }
    Box(Modifier.weight(1f).fillMaxWidth()) {
        when (page) {
            SheetPage.Service -> ServicePick(m, served.id, flat = true) { id ->
                if (id == "add" || m.unset(id)) close() else page = SheetPage.Main
                m.choose(id, talk.seat)
            }
            SheetPage.Models -> served.config?.let { config ->
                ModelPick(m, config, served.model, flat = true, pick = pick)
            }
            else -> {
                val scroll = rememberScrollState()
                Column(Modifier.fillMaxSize().fadingBar(scroll).verticalScroll(scroll).padding(horizontal = s(4)).padding(bottom = s(6)), Arrangement.spacedBy(s(3))) {
                    if (page == SheetPage.Tuning) Tuning(m, talk, served) { page = SheetPage.Main }
                    else {
                        Surface { SheetLink("sheet-service", tr("サービス"), served.name, served.mark) { page = SheetPage.Service } }
                        served.config?.let { Favorites(m, served, it, pick) }
                        val tuned = if (served.ready) m.tuned(served) else null
                        if (tuned != null) Surface { SheetLink("sheet-effort", tunedName, tuned) { page = SheetPage.Tuning } }
                        if (served.config != null) Surface { SheetLink("sheet-models", tr("他のモデル"), "") { page = SheetPage.Models } }
                    }
                }
            }
        }
    }
}

@Composable
private fun Favorites(m: Mobile, served: Served, config: Connection, pick: (String) -> Unit) {
    val rows = m.models(config)
    val picks = rows.filter { it.optBoolean("pick") }
    val first = picks.ifEmpty { rows.take(4) }
    val shown = if (served.model.isEmpty() || first.any { it.text("id") == served.model }) first
    else listOf(rows.firstOrNull { it.text("id") == served.model } ?: json("id" to served.model, "name" to m.modelName(config, served.model))) + picks.ifEmpty { first.take(3) }
    val list = m.listed(config)
    list?.fault?.takeIf { it.isNotEmpty() }?.let { Txt(it, size = Size.XS, color = C.danger) }
    if (shown.isEmpty()) {
        if (list?.busy == true) Box(Modifier.fillMaxWidth().padding(s(4)), Alignment.Center) { Spinner() }
        return
    }
    Surface {
        for ((index, row) in shown.withIndex()) {
            val id = row.text("id")
            if (index > 0) Rule()
            SheetChoice("model:$id", row.text("name"), id == served.model) { pick(id) }
        }
    }
}

@Composable
private fun Tuning(m: Mobile, talk: Talk, served: Served, back: () -> Unit) {
    val depths = m.depths(served)
    if (depths.isNotEmpty()) Surface {
        for ((index, depth) in depths.withIndex()) {
            val (id, label) = depth
            if (index > 0) Rule()
            SheetChoice("effort:$id", label, id == served.effort) {
                talk.seat.effort(id)
                back()
            }
        }
    }
    for (knob in m.knobs(served)) Stack(gap = s(1)) {
        Quiet(knob.text("name"), Modifier.padding(start = s(4)))
        Surface {
            for ((index, choice) in knob.rows("choices").withIndex()) {
                val id = choice.text("id")
                if (index > 0) Rule()
                SheetChoice("${knob.text("id")}:$id", choice.text("name"), id == knob.text("value")) { talk.seat.param(knob.text("id"), id) }
            }
        }
    }
}

@Composable
private fun Surface(content: @Composable ColumnScope.() -> Unit) =
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(u(22))).background(C.muted.copy(alpha = .5f)), content = content)

@Composable
private fun Rule() = Box(Modifier.fillMaxWidth().padding(horizontal = s(4)).height(1.dp).background(C.border))

@Composable
private fun SheetChoice(tag: String, label: String, on: Boolean, run: () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = TOUCH + s(2)).press(tag, label, active = C.pressed, run = run).semantics { selected = on }.padding(horizontal = s(4), vertical = s(2)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    Box(Modifier.weight(1f).horizontalScroll(rememberScrollState())) { Txt(label, lines = 1) }
    if (on) Icon("check", size = rem(1.25f), tint = C.primary)
}

@Composable
private fun SheetLink(tag: String, label: String, value: String, mark: Badged? = null, run: () -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = TOUCH + s(2)).press(tag, if (value.isEmpty()) label else "$label: $value", active = C.pressed, run = run).padding(horizontal = s(4)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    Txt(label)
    Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) { if (value.isNotEmpty()) Quiet(value, lines = 1) }
    if (mark != null) Mark(mark)
    Icon("chevron-right", size = rem(1), tint = C.mutedText)
}

@Composable
fun PickRow(tag: String, label: String, on: Boolean, mark: Badged? = null, run: () -> Unit) = Row(
    Modifier.fillMaxWidth().press(tag, base = if (on) C.accent else Color.Transparent, active = C.pressed, corner = Round.md, run = run).padding(horizontal = s(2), vertical = s(1)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    Box(Modifier.width(rem(1))) { if (on) Icon("check", size = rem(1)) }
    Txt(label, Modifier.weight(1f), lines = 1)
    if (mark != null) Mark(mark)
}

@Composable
private fun Picker(find: String, change: (String) -> Unit, more: @Composable RowScope.() -> Unit = {}, flat: Boolean = false, content: @Composable ColumnScope.() -> Unit) =
    Column(if (flat) Modifier.fillMaxSize().padding(horizontal = s(3)) else Modifier.width(u(280)).rise(Rise.Mid, Round.md).panel(C.popover, C.border, Round.md)) {
        Line(Modifier.fillMaxWidth().bottomLine().padding(s(1)), s(1)) {
            Finder(find, change, tr("検索"), Modifier.weight(1f), "pick-search")
            more()
        }
        val scroll = rememberScrollState()
        val side = rememberScrollState()
        Column(Modifier.fillMaxWidth().then(if (flat) Modifier.weight(1f) else Modifier.heightIn(max = u(320))).fadingBar(scroll).verticalScroll(scroll)) {
            CompositionLocalProvider(LocalSide provides side) {
                Column(Modifier.horizontalScroll(side).widthIn(min = u(280)).width(IntrinsicSize.Max).padding(s(1)).testTag("pick-list"), content = content)
            }
        }
    }

private val LocalSide = compositionLocalOf<ScrollState?> { null }

@Composable
private fun Modifier.held(): Modifier {
    val side = LocalSide.current ?: return this
    return offset { IntOffset(side.value, 0) }
}

@Composable
private fun Finder(text: String, change: (String) -> Unit, tip: String, modifier: Modifier = Modifier, tag: String = tip) = Line(modifier.heightIn(min = TOUCH).padding(start = s(2)), s(1)) {
    Icon("search", size = s(3.5f), tint = C.mutedText)
    Entry(text, change, Modifier.weight(1f), tr("検索"), tip = tip, bare = true, clear = true, tag = tag)
}

@Composable
private fun Heading(text: String) = Box(Modifier.held().fillMaxWidth().heightIn(min = rem(Size.SM * 1.618f) + s(2)).padding(horizontal = s(2)).padding(bottom = s(1)), contentAlignment = Alignment.BottomStart) { Quiet(text, lines = 1) }

@Composable
fun ServicePick(m: Mobile, on: String, flat: Boolean = false, pick: (String) -> Unit) {
    if (!m.mirrored) LoadPcs(m)
    LaunchedEffect(m.profile) { m.findAgents() }
    var find by remember { mutableStateOf("") }
    val rows by remember(m) { derivedStateOf { m.services().filter { "${m.called(it)} ${it.text("badge")} ${it.text("group")}".contains(find.trim(), true) } } }
    val ask by remember(m) { derivedStateOf { m.shelfAsk() } }
    var late by remember { mutableStateOf<List<JSONObject>?>(null) }
    LaunchedEffect(ask) {
        val now = ask
        late = offMain { m.shelve(now) }
    }
    val groups = m.shelf.takeIf { it.first == ask }?.second ?: late
    Awaited(groups != null)
    val arrival = LocalArrival.current
    var limit by remember { mutableIntStateOf(16) }
    LaunchedEffect(arrival, rows.size) {
        if (limit >= rows.size) return@LaunchedEffect
        if (arrival != null) snapshotFlow { arrival.over }.first { it }
        while (limit < rows.size) {
            withFrameNanos { }
            limit += 8
        }
    }
    Picker(find, { find = it }, flat = flat) {
        for (family in Family.front(groups?.let { m.shelved(rows, it) }.orEmpty(), limit)) {
            Heading(family.name)
            for (row in family.rows) PickRow("service:${row.text("id")}", if (row.optBoolean("signedOut")) tr("{name}・要サインイン", "name" to m.called(row)) else m.called(row), row.text("id") == on, mark = remember(row) { Badged.of(row) }) { pick(row.text("id")) }
        }
        if (rows.isEmpty()) Quiet(tr("見つかりません"), Modifier.padding(s(2)), Size.SM)
        if (m.mirrored && limit >= rows.size) PickRow("service:add", tr("サービスを追加"), false) { pick("add") }
    }
}

@Composable
fun ModelPick(m: Mobile, config: Connection, on: String, flat: Boolean = false, pick: (String) -> Unit) {
    var find by remember { mutableStateOf("") }
    val models = m.models(config)
    val word = find.trim()
    val rows = models.filter { word.isEmpty() || it.text("name").contains(word, true) || it.text("id").contains(word, true) }
    LaunchedEffect(config.endpoint) { m.listModels(config, false) }
    Picker(find, { find = it }, more = {
        Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = tr("モデル一覧を更新"), enabled = m.lists(config), busy = m.listed(config)?.busy ?: false) { m.listModels(config, true) }
    }, flat = flat) {
        m.listed(config)?.fault?.takeIf { it.isNotEmpty() }?.let { Txt(it, Modifier.held().width(u(280) - s(2)).padding(horizontal = s(3), vertical = s(2)), Size.XS, C.danger) }
        for ((group, list) in rows.groupBy { it.text("group") }) {
            if (group.isNotEmpty()) Heading(group)
            for (row in list) {
                val id = row.text("id")
                PickRow("model:$id", row.text("name"), id == on) { pick(id) }
            }
        }
        val list = m.listed(config)
        val empty = when {
            rows.isNotEmpty() -> ""
            word.isNotEmpty() -> tr("見つかりません")
            list?.busy == true -> tr("読み込み中")
            list?.fault.isNullOrEmpty() -> tr("モデルはありません")
            else -> ""
        }
        if (empty.isNotEmpty()) Quiet(empty, Modifier.padding(s(2)), Size.SM)
    }
}

@Composable
fun ShellSetting(m: Mobile, row: JSONObject, modifier: Modifier) {
    LoadPcs(m)
    Central(row.text("text"), modifier, "menu:${row.text("id")}", row.text("name")) { at ->
        m.layers.popup(at) { layer ->
            ShellPick(m, row) {
                m.layers.close(layer)
                m.put(row, it)
            }
        }
    }
}

@Composable
private fun ShellPick(m: Mobile, row: JSONObject, pick: (String) -> Unit) = Popover(Modifier.width(u(280)), corner = Round.md) {
    val value = row.text("value")
    PickRow("shell:auto", tr("自動"), value.isEmpty()) { pick("") }
    for (pc in m.remote.pcs) key(pc.text("id")) {
        PcShells(m, pc, row.text("shell").takeIf { pc.text("id") == row.text("pc") }, pick)
    }
    PickRow("shell:off", tr("使わない"), value == "off") { pick("off") }
}

@Composable
private fun PcShells(m: Mobile, row: JSONObject, on: String?, pick: (String) -> Unit) {
    val pc = row.text("id")
    val link = rememberLink(m, pc)
    val choose = { shell: String, name: String -> pick(json("pc" to pc, "shell" to shell, "name" to name).toString()) }
    Line(Modifier.fillMaxWidth(), s(1)) {
        Box(Modifier.weight(1f)) { PickRow("shell:$pc", row.text("name"), on == "") { choose("", "") } }
        if (!link.ready) Box(Modifier.padding(end = s(2))) { PcState(link) }
    }
    for (shell in link.shells) Box(Modifier.padding(start = s(4))) {
        val id = shell.text("id")
        PickRow("shell:$pc:$id", shell.text("name"), on == id) { choose(id, shell.text("name")) }
    }
}
