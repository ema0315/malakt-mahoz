package app.malakt.mobile

import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.isSpecified
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.animation.core.LinearEasing
import kotlin.math.PI
import kotlin.math.sin
import androidx.compose.runtime.SideEffect

class Arrival {
    var left by mutableIntStateOf(0)
    var over by mutableStateOf(false)

    suspend fun wait(limit: Long) {
        withTimeoutOrNull(limit) { snapshotFlow { left }.first { it == 0 } }
    }
}

val LocalArrival = compositionLocalOf<Arrival?> { null }

@Composable
fun Awaited(ready: Boolean) {
    val arrival = LocalArrival.current
    DisposableEffect(arrival, ready) {
        if (!ready && arrival != null) arrival.left += 1
        onDispose { if (!ready && arrival != null) arrival.left -= 1 }
    }
}

sealed class Layer {
    val shown = Animatable(0f)
    var leaving by mutableStateOf(false)
    open val scrim get() = 0f
    val arrival = Arrival()
    var typed = false
    var refused by mutableIntStateOf(0)
}

enum class Corner { TopLeft, TopRight, TopCenter, BottomLeft, Free }

class MenuLayer(val at: Rect, val corner: Corner, val edge: Dp, val content: @Composable (MenuLayer) -> Unit) : Layer()

class DialogLayer(
    title: String,
    val width: Dp,
    val tall: Boolean,
    val bare: Boolean,
    val leave: () -> Boolean,
    val content: @Composable ColumnScope.(DialogLayer) -> Unit,
) : Layer() {
    var title by mutableStateOf(title)
    var sheet = false
    override val scrim get() = 1f
}

class Notice(val texts: List<String>) {
    val text get() = texts.last()
}
class Tip(val text: String, val at: Rect)

class Choice(
    val label: String = "",
    val icon: String = "",
    val checked: Boolean? = null,
    val kind: String = "",
    val tint: Color? = null,
    val face: org.json.JSONObject? = null,
    val danger: Boolean = false,
    val menu: List<Choice>? = null,
    val whole: Boolean = false,
    val enabled: Boolean = true,
    val run: () -> Unit = {},
)

class Layers(private val scope: CoroutineScope) {
    val stack = mutableStateListOf<Layer>()
    var notice by mutableStateOf<Notice?>(null)
        private set
    var tip by mutableStateOf<Tip?>(null)
        private set
    private var hint: Job? = null
    var blur: () -> Unit = {}
    private var veiled by mutableStateOf(emptySet<Layer>())
    val open get() = stack.any { it !in veiled }

    fun veiled(layer: Layer) = layer in veiled

    fun veil() {
        closeMenus()
        hush()
        blur()
        veiled = stack.filterNot { it.leaving }.toSet()
    }

    fun unveil() {
        veiled = emptySet()
    }

    private fun open(layer: Layer, time: Int) {
        tip = null
        if (layer !is MenuLayer) blur()
        stack.add(layer)
        scope.launch {
            repeat(2) { withFrameNanos { } }
            layer.arrival.wait(250)
            if (!layer.leaving) layer.shown.animateTo(1f, tween(Look.span(time), easing = Quint))
            layer.arrival.over = true
        }
    }

    fun popup(at: Rect, corner: Corner = Corner.TopLeft, edge: Dp = 8.dp, content: @Composable (MenuLayer) -> Unit) = open(MenuLayer(at, corner, edge, content), 140)

    fun menu(at: Rect, items: List<Choice>, corner: Corner = Corner.TopLeft, most: Dp = Dp.Unspecified) {
        if (items.isNotEmpty()) popup(at, corner) { Choices(items, it, most) }
    }

    fun dialog(
        title: String,
        width: Dp = 460.dp,
        tall: Boolean = false,
        bare: Boolean = false,
        leave: () -> Boolean = { true },
        content: @Composable ColumnScope.(DialogLayer) -> Unit,
    ) = DialogLayer(title, width, tall, bare, leave, content).also { open(it, 200) }

    fun sheet(content: @Composable ColumnScope.(DialogLayer) -> Unit) {
        open(DialogLayer("", Dp.Infinity, true, true, { true }, content).also { it.sheet = true }, 200)
    }

    fun close(layer: Layer) {
        if (layer.leaving) return
        if (layer !is MenuLayer) blur()
        layer.leaving = true
        scope.launch {
            layer.shown.animateTo(0f, tween(Look.span(if (layer is MenuLayer) 90 else 150), easing = Quint))
            stack.remove(layer)
        }
    }

    fun closeMenus() = stack.filterIsInstance<MenuLayer>().forEach(::close)

    fun clear() = stack.toList().forEach(::close)

    fun outside(layer: Layer): Boolean {
        if (layer !is DialogLayer) return true
        if (!layer.typed) return layer.leave()
        layer.refused++
        return false
    }

    fun back(): Boolean {
        val top = stack.lastOrNull { !it.leaving && it !in veiled } ?: return false
        if (outside(top)) close(top)
        return true
    }

    fun say(text: String) {
        if (text.isEmpty()) return
        notice = Notice(notice?.texts.orEmpty() - text + text)
    }

    var info by mutableStateOf<String?>(null)
        private set
    private var fading: Job? = null

    fun inform(text: String) {
        if (text.isEmpty()) return
        fading?.cancel()
        info = text
        fading = scope.launch {
            delay(3_000)
            info = null
        }
    }

    fun unfold() {
        val texts = notice?.texts ?: return
        hush()
        dialog(tr("エラー")) {
            val clipboard = LocalClipboardManager.current
            SelectionContainer { Stack(Modifier.fillMaxWidth(), s(2)) { texts.asReversed().forEach { Txt(it) } } }
            Foot { Btn(tr("コピー"), "copy", tag = "fault-copy") { clipboard.setText(AnnotatedString(texts.joinToString("\n"))) } }
        }
    }

    fun hush() {
        notice = null
    }

    fun tip(text: String, at: Rect) {
        if (text.isEmpty()) return
        hint?.cancel()
        tip = Tip(text, at)
        hint = scope.launch {
            delay(1600)
            tip = null
        }
    }

    fun confirm(title: String, body: String, action: String, danger: Boolean = true, run: () -> Unit) =
        dialog(title) { layer ->
            if (body.isNotEmpty()) Quiet(body, size = Size.SM)
            Foot {
                Btn(tr("キャンセル")) { close(layer) }
                Btn(action, fill = if (danger) Fill.Danger else Fill.Primary, tag = "confirm") { close(layer); run() }
            }
        }
}

val LocalLayers = staticCompositionLocalOf<Layers> { error("layers") }

@Composable
fun Layer.Holds(typed: Boolean) = SideEffect { this.typed = typed }

@Composable
fun Foot(content: @Composable RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2), Alignment.End), Alignment.CenterVertically, content,
)

fun Modifier.covered(on: Boolean) = if (on) clearAndSetSemantics { } else this

private fun Modifier.unplaced() = layout { inside, limits ->
    val size = inside.measure(limits)
    layout(size.width, size.height) { }
}

private fun Modifier.numb() = pointerInput(Unit) {
    awaitPointerEventScope { while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() } }
}

@Composable
fun Host(layers: Layers, content: @Composable () -> Unit) = CompositionLocalProvider(LocalLayers provides layers) {
    val focus = LocalFocusManager.current
    SideEffect { layers.blur = { focus.clearFocus() } }
    Box(Modifier.fillMaxSize()) {
        val top = layers.stack.indexOfLast { it !is MenuLayer && !it.leaving && !layers.veiled(it) }
        Box(Modifier.fillMaxSize().covered(top >= 0)) { content() }
        layers.stack.forEachIndexed { index, layer -> key(layer) { Show(layer, layers, index < top) } }
        layers.tip?.let { Bubble(it) }
        layers.notice?.let { Toast(it, layers) }
        layers.info?.let { Info(it) }
    }
}

@Composable
private fun Show(layer: Layer, layers: Layers, covered: Boolean) {
    val focus = LocalFocusManager.current
    Box(
        Modifier.fillMaxSize().then(if (layers.veiled(layer)) Modifier.unplaced() else Modifier).covered(covered || layers.veiled(layer)).then(if (layer.leaving) Modifier.numb() else Modifier).imePadding()
            .then(if (layer.scrim > 0f) Modifier.drawBehind { drawRect(C.overlay.copy(alpha = C.overlay.alpha * layer.shown.value)) } else Modifier)
            .semantics { paneTitle = (layer as? DialogLayer)?.title.orEmpty() }
            .pointerInput(layer) {
                detectTapGestures {
                    focus.clearFocus()
                    if (layers.outside(layer)) layers.close(layer)
                }
            },
    ) {
        when (layer) {
            is MenuLayer -> Anchored(layer.at, Modifier.graphicsLayer { alpha = layer.shown.value; translationY = (1f - alpha) * -4.dp.toPx() }, layer.corner, layer.edge) {
                Box(Modifier.pointerInput(Unit) { detectTapGestures { } }) { CompositionLocalProvider(LocalArrival provides layer.arrival) { layer.content(layer) } }
            }
            is DialogLayer -> CompositionLocalProvider(LocalArrival provides layer.arrival) { Frame(layer, { layers.outside(layer) }) { layers.close(layer) } }
        }
    }
}

@Composable
private fun BoxScope.Frame(layer: DialogLayer, outside: () -> Boolean, close: () -> Unit) {
    val shake = remember { Animatable(1f) }
    LaunchedEffect(layer.refused) {
        if (layer.refused == 0) return@LaunchedEffect
        shake.snapTo(0f)
        shake.animateTo(1f, tween(Look.span(300), easing = LinearEasing))
    }
    if (layer.sheet) return Box(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.BottomCenter) {
        val shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp)
        Column(
            Modifier.graphicsLayer {
                alpha = layer.shown.value
                translationY = (1f - alpha) * 48.dp.toPx()
            }
                .pullsDown { outside().also { if (it) close() } }
                .fillMaxWidth().fillMaxHeight(.92f)
                .clip(shape).background(C.background).edge(1.dp, C.border, shape)
                .pointerInput(Unit) { detectTapGestures { } }.padding(top = s(2)),
            Arrangement.spacedBy(s(2)),
        ) {
            Box(Modifier.align(Alignment.CenterHorizontally).size(u(40), u(5)).clip(shape).background(C.mutedText.copy(alpha = .5f)))
            layer.content(this, layer)
        }
    }
    BoxWithConstraints(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.Center) {
        val corner = if (Look.floating) 20.dp else Round.lg
        val most = maxHeight * .9f
        Column(
            Modifier.graphicsLayer {
                alpha = layer.shown.value
                translationY = (1f - alpha) * 12.dp.toPx()
                translationX = sin(shake.value * 6f * PI.toFloat()) * (1f - shake.value) * 10.dp.toPx()
            }
                .pullsDown { outside().also { if (it) close() } }
                .width(minOf(layer.width, maxWidth * .94f)).then(if (layer.tall) Modifier.height(most) else Modifier.heightIn(max = most))
                .rise(Rise.High, corner).panel(C.background, C.border, corner)
                .pointerInput(Unit) { detectTapGestures { } }.padding(vertical = s(4)),
            Arrangement.spacedBy(s(3)),
        ) {
            Row(Modifier.fillMaxWidth().padding(horizontal = s(4)), Arrangement.spacedBy(s(2)), Alignment.CenterVertically) {
                Txt(layer.title, Modifier.weight(1f).heads().testTag("dialog-title"), Size.LG, lines = 1)
                Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("閉じる"), tag = "dialog-close") { if (layer.leave()) close() }
            }
            if (layer.bare) layer.content(this, layer)
            else {
                val scroll = rememberScrollState()
                Column(
                    Modifier.weight(1f, fill = layer.tall).fadingBar(scroll).verticalScroll(scroll).padding(horizontal = s(4)),
                    Arrangement.spacedBy(s(3)),
                ) { layer.content(this, layer) }
            }
        }
    }
}

@Composable
fun Anchored(at: Rect, modifier: Modifier = Modifier, corner: Corner = Corner.TopLeft, edge: Dp = 8.dp, content: @Composable () -> Unit) = Layout(content, modifier.fillMaxSize()) { items, limits ->
    val rim = edge.roundToPx()
    val gap = s(1).roundToPx()
    val wide = limits.maxWidth
    val high = limits.maxHeight
    val placed = items.map { it.measure(Constraints(maxWidth = (wide - 2 * rim).coerceAtLeast(0), maxHeight = (high - 2 * rim).coerceAtLeast(0))) }
    layout(wide, high) {
        for (item in placed) {
            val left = when (corner) {
                Corner.TopRight -> at.right - item.width
                Corner.TopCenter -> at.center.x - item.width / 2f
                else -> at.left
            }
            val under = at.bottom + gap
            val over = at.top - gap - item.height
            val above = corner == Corner.BottomLeft || corner == Corner.Free && under + item.height > high - rim && over >= rim
            val top = if (above) over else under
            item.place(
                left.roundToInt().coerceIn(rim, maxOf(rim, wide - rim - item.width)),
                top.roundToInt().coerceIn(rim, maxOf(rim, high - rim - item.height)),
            )
        }
    }
}

@Composable
fun Popover(
    modifier: Modifier = Modifier, pad: Dp = s(1), corner: Dp = Round.lg, gap: Dp = 0.dp, scroll: ScrollState = rememberScrollState(),
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(
        modifier.rise(Rise.Mid, corner).panel(C.popover, C.border, corner).fadingBar(scroll).verticalScroll(scroll).padding(pad),
        Arrangement.spacedBy(gap), content = content,
    )
}

@Composable
fun Choices(items: List<Choice>, layer: MenuLayer, most: Dp = Dp.Unspecified) {
    val layers = LocalLayers.current
    val led = items.any { it.checked == true || it.icon.isNotEmpty() }
    val scroll = rememberScrollState()
    val picked = items.indexOfFirst { it.checked == true }
    var aim by remember { mutableIntStateOf(0) }
    LaunchedEffect(aim) { scroll.scrollTo(aim) }
    val high = if (most.isSpecified) most else minOf(with(LocalDensity.current) { LocalWindowInfo.current.containerSize.height.toDp() } / 2, rem(28.125f))
    Popover(Modifier.width(IntrinsicSize.Max).widthIn(rem(8), rem(20)).heightIn(max = high), corner = Round.md, gap = s(.5f), scroll = scroll) {
        for ((index, item) in items.withIndex()) key(index) {
            when (item.kind) {
                "line" -> Box(Modifier.fillMaxWidth().bleed(s(1)).padding(vertical = s(.5f)).height(2.dp).background(C.border))
                "heading" -> Quiet(item.label, Modifier.padding(horizontal = s(2), vertical = s(1)))
                else -> Option(item, led, if (index == picked) Modifier.onPlaced { aim = it.positionInParent().y.roundToInt() } else Modifier) { bounds ->
                    if (item.menu != null) layers.menu(bounds, item.menu)
                    else {
                        layers.closeMenus()
                        item.run()
                    }
                }
            }
        }
    }
}

@Composable
private fun Option(item: Choice, led: Boolean, modifier: Modifier, run: (Rect) -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val color = if (!item.enabled) C.mutedText else if (item.danger) C.danger else C.popoverText
    Row(
        modifier.fillMaxWidth().keep { bounds = it }.semantics { item.checked?.let { selected = it } }.press("menu:${item.label}", enabled = item.enabled, active = C.accent, corner = minOf(8.dp, Round.md)) { run(bounds) }
            .heightIn(min = rem(1.625f)).padding(horizontal = s(2)),
        Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
    ) {
        if (led) Box(Modifier.width(rem(.75f)), contentAlignment = Alignment.Center) {
            if (item.icon.isNotEmpty()) Icon(item.icon, size = rem(.75f), tint = item.tint ?: color)
            else if (item.checked == true) Icon("check", size = rem(.75f), tint = color)
        }
        Line(Modifier.weight(1f)) {
            if (item.face != null) Speaker(item.face, u(20))
            Txt(item.label, if (item.whole) Modifier.width(u(248)) else Modifier.weight(1f, fill = false), color = color, lines = if (item.whole) Int.MAX_VALUE else 1)
            if (item.kind == "main") MainStar()
        }
        if (item.menu != null) Icon("chevron-right", size = rem(.75f), tint = C.mutedText)
    }
}

fun Modifier.keep(change: (Rect) -> Unit): Modifier = onGloballyPositioned { change(it.boundsInRoot()) }

@Composable
private fun Bubble(tip: Tip) = Anchored(tip.at, corner = Corner.Free) {
    Box(Modifier.rise(Rise.Low, Round.md).panel(C.popover, C.border, Round.md).padding(horizontal = s(2), vertical = s(1))) {
        Txt(tip.text, size = Size.XS, color = C.popoverText, lines = 1)
    }
}

@Composable
private fun BoxScope.Info(text: String) {
    val shade = remember(text) { Animatable(1f) }
    LaunchedEffect(text) {
        delay(2_700)
        shade.animateTo(0f, tween(300))
    }
    Box(
        Modifier.align(Alignment.TopCenter).safeDrawingPadding().padding(start = s(4), end = s(4), top = reach(s(7)) * 2 + s(6))
            .graphicsLayer { alpha = shade.value }
            .rise(Rise.Mid, Round.md).panel(C.popover.copy(alpha = .8f), C.border, Round.md)
            .semantics(mergeDescendants = false) { liveRegion = LiveRegionMode.Polite }
            .testTag("info").padding(horizontal = s(3), vertical = s(2)),
    ) {
        Txt(text, color = C.popoverText)
    }
}

@Composable
private fun BoxScope.Toast(notice: Notice, layers: Layers) {
    Row(
        Modifier.align(Alignment.TopCenter).safeDrawingPadding().padding(start = s(4), end = s(4), top = reach(s(7)) + s(4))
            .rise(Rise.Mid, Round.md).panel(C.popover.copy(alpha = .85f), C.danger, Round.md)
            .pointerInput(notice) { detectTapGestures { layers.unfold() } }
            .semantics(mergeDescendants = false) { liveRegion = LiveRegionMode.Assertive }
            .testTag("toast").padding(horizontal = s(3), vertical = s(2)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Txt(notice.text, Modifier.weight(1f, fill = false), color = C.popoverText, lines = 2)
        if (notice.texts.size > 1) Txt("+${notice.texts.size - 1}", size = Size.XS, color = C.popoverText)
        RemoveX(tr("閉じる"), "toast-close") { layers.hush() }
    }
}

fun Modifier.fadingBar(state: ScrollState): Modifier = bar(state.isScrollInProgress) {
    if (state.maxValue <= 0) null
    else {
        val whole = state.maxValue + state.viewportSize.toFloat()
        state.value / whole to state.viewportSize / whole
    }
}

fun Modifier.fadingBar(state: LazyListState): Modifier = bar(state.isScrollInProgress) {
    val info = state.layoutInfo
    val seen = info.visibleItemsInfo
    if (seen.isEmpty() || (!state.canScrollForward && !state.canScrollBackward)) null
    else {
        val each = seen.sumOf { it.size } / seen.size.toFloat() + info.mainAxisItemSpacing
        val whole = each * info.totalItemsCount
        val at = each * seen.first().index - seen.first().offset
        val high = (info.viewportEndOffset - info.viewportStartOffset).toFloat()
        (at / whole).coerceIn(0f, 1f) to (high / whole).coerceIn(.05f, 1f)
    }
}

fun Modifier.fadingBar(state: LazyGridState): Modifier = bar(state.isScrollInProgress) {
    val info = state.layoutInfo
    val seen = info.visibleItemsInfo
    if (seen.isEmpty() || (!state.canScrollForward && !state.canScrollBackward)) null
    else {
        val across = seen.maxOf { it.column } + 1
        val each = seen.maxOf { it.size.height }.toFloat() + info.mainAxisItemSpacing
        val whole = each * ((info.totalItemsCount + across - 1) / across)
        val at = each * seen.first().row - seen.first().offset.y
        val high = (info.viewportEndOffset - info.viewportStartOffset).toFloat()
        (at / whole).coerceIn(0f, 1f) to (high / whole).coerceIn(.05f, 1f)
    }
}

private fun Modifier.bar(moving: Boolean, place: () -> Pair<Float, Float>?): Modifier = composed {
    val shown = remember { Animatable(0f) }
    LaunchedEffect(moving) {
        if (moving) shown.animateTo(1f, tween(Look.span(100)))
        else if (shown.value > 0f) {
            delay(700)
            shown.animateTo(0f, tween(Look.span(250)))
        }
    }
    drawWithContent {
        drawContent()
        val at = place()
        if (at != null && shown.value > 0f) {
            val wide = 4.dp.toPx()
            val high = (size.height * at.second).coerceAtLeast(24.dp.toPx())
            val top = (size.height * at.first).coerceAtMost(size.height - high)
            drawRoundRect(
                C.thumb.copy(alpha = C.thumb.alpha * shown.value), Offset(size.width - wide - 2.dp.toPx(), top),
                androidx.compose.ui.geometry.Size(wide, high), CornerRadius(wide / 2),
            )
        }
    }
}
