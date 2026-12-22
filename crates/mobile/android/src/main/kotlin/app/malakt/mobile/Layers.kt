package app.malakt.mobile

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

sealed class Layer {
    val shown = Animatable(0f)
    var leaving by mutableStateOf(false)
    open val scrim get() = 0f
}

class MenuLayer(val at: Rect, val over: Boolean, val content: @Composable (MenuLayer) -> Unit) : Layer()

class DialogLayer(
    val title: String,
    val width: Dp,
    val tall: Boolean,
    val bare: Boolean,
    val leave: () -> Boolean,
    val content: @Composable ColumnScope.(DialogLayer) -> Unit,
) : Layer() {
    override val scrim get() = 1f
}

class DrawerLayer(val width: Dp, val content: @Composable (DrawerLayer) -> Unit) : Layer() {
    override val scrim get() = 1f
}

class Notice(val text: String, val danger: Boolean, val undo: (() -> Unit)?)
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
    val run: () -> Unit = {},
)

class Layers(private val scope: CoroutineScope) {
    val stack = mutableStateListOf<Layer>()
    var notice by mutableStateOf<Notice?>(null)
        private set
    var tip by mutableStateOf<Tip?>(null)
        private set
    private var clock: Job? = null
    private var hint: Job? = null
    var blur: () -> Unit = {}

    private fun open(layer: Layer, time: Int) {
        tip = null
        if (layer !is MenuLayer) blur()
        stack.add(layer)
        scope.launch { layer.shown.animateTo(1f, tween(time, easing = Quint)) }
    }

    fun popup(at: Rect, over: Boolean = false, content: @Composable (MenuLayer) -> Unit) = open(MenuLayer(at, over, content), 140)

    fun menu(at: Rect, items: List<Choice>) {
        if (items.isNotEmpty()) popup(at) { Choices(items, it) }
    }

    fun dialog(
        title: String,
        width: Dp = 460.dp,
        tall: Boolean = false,
        bare: Boolean = false,
        leave: () -> Boolean = { true },
        content: @Composable ColumnScope.(DialogLayer) -> Unit,
    ) = open(DialogLayer(title, width, tall, bare, leave, content), 200)

    fun drawer(width: Dp, content: @Composable (DrawerLayer) -> Unit) = open(DrawerLayer(width, content), 200)

    fun close(layer: Layer) {
        if (layer.leaving) return
        if (layer !is MenuLayer) blur()
        layer.leaving = true
        scope.launch {
            layer.shown.animateTo(0f, tween(if (layer is MenuLayer) 90 else 150, easing = Quint))
            stack.remove(layer)
        }
    }

    fun closeMenus() = stack.filterIsInstance<MenuLayer>().forEach(::close)

    fun clear() = stack.toList().forEach(::close)

    fun back(): Boolean {
        val top = stack.lastOrNull { !it.leaving } ?: return false
        if (top !is DialogLayer || top.leave()) close(top)
        return true
    }

    fun say(text: String, danger: Boolean = false, undo: (() -> Unit)? = null) {
        if (text.isEmpty()) return
        clock?.cancel()
        notice = Notice(text, danger, undo)
        clock = scope.launch {
            delay(if (danger || undo != null) 6000 else 2600)
            notice = null
        }
    }

    fun hush() {
        clock?.cancel()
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
                Btn("キャンセル") { close(layer) }
                Btn(action, fill = if (danger) Fill.Danger else Fill.Primary, tag = "confirm") { close(layer); run() }
            }
        }
}

val LocalLayers = staticCompositionLocalOf<Layers> { error("layers") }

@Composable
fun Foot(content: @Composable RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2), Alignment.End), Alignment.CenterVertically, content,
)

fun Modifier.covered(on: Boolean) = if (on) clearAndSetSemantics { } else this

@Composable
fun Host(layers: Layers, content: @Composable () -> Unit) = CompositionLocalProvider(LocalLayers provides layers) {
    val focus = LocalFocusManager.current
    SideEffect { layers.blur = { focus.clearFocus() } }
    Box(Modifier.fillMaxSize()) {
        val top = layers.stack.indexOfLast { it !is MenuLayer && !it.leaving }
        Box(Modifier.fillMaxSize().covered(top >= 0)) { content() }
        layers.stack.forEachIndexed { index, layer -> key(layer) { Show(layer, layers, index < top) } }
        layers.tip?.let { Bubble(it) }
        layers.notice?.let { Toast(it, layers) }
    }
}

@Composable
private fun Show(layer: Layer, layers: Layers, covered: Boolean) {
    val at = layer.shown.value
    val focus = LocalFocusManager.current
    Box(
        Modifier.fillMaxSize().covered(covered).imePadding()
            .then(if (layer.scrim > 0f) Modifier.background(C.overlay.copy(alpha = C.overlay.alpha * at)) else Modifier)
            .semantics { paneTitle = (layer as? DialogLayer)?.title.orEmpty() }
            .pointerInput(layer) {
                detectTapGestures {
                    focus.clearFocus()
                    if (layer !is DialogLayer || layer.leave()) layers.close(layer)
                }
            },
    ) {
        when (layer) {
            is MenuLayer -> Anchored(layer.at, Modifier.graphicsLayer { alpha = at; translationY = (1f - at) * -4.dp.toPx() }, layer.over) {
                Box(Modifier.pointerInput(Unit) { detectTapGestures { } }) { layer.content(layer) }
            }
            is DialogLayer -> Frame(layer, at) { layers.close(layer) }
            is DrawerLayer -> Box(
                Modifier.fillMaxHeight().width(layer.width).graphicsLayer { translationX = (at - 1f) * size.width }
                    .background(C.background).pointerInput(Unit) { detectTapGestures { } },
            ) { layer.content(layer) }
        }
    }
}

@Composable
private fun BoxScope.Frame(layer: DialogLayer, at: Float, close: () -> Unit) {
    BoxWithConstraints(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.Center) {
        val corner = if (Look.floating) 20.dp else Round.lg
        val most = maxHeight * .9f
        Column(
            Modifier.graphicsLayer { alpha = at; translationY = (1f - at) * 12.dp.toPx() }
                .width(minOf(layer.width, maxWidth * .94f)).then(if (layer.tall) Modifier.height(most) else Modifier.heightIn(max = most))
                .rise(Rise.High, corner).panel(C.background, C.border, corner)
                .pointerInput(Unit) { detectTapGestures { } }.padding(vertical = s(4)),
            Arrangement.spacedBy(s(3)),
        ) {
            Row(Modifier.fillMaxWidth().padding(horizontal = s(4)), Arrangement.spacedBy(s(2)), Alignment.CenterVertically) {
                Txt(layer.title, Modifier.weight(1f).testTag("dialog-title"), Size.LG, lines = 1)
                Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = "閉じる", tag = "dialog-close") { if (layer.leave()) close() }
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
fun Anchored(at: Rect, modifier: Modifier = Modifier, over: Boolean = false, content: @Composable () -> Unit) = Layout(content, modifier.fillMaxSize()) { items, limits ->
    val edge = 8.dp.roundToPx()
    val gap = 4.dp.roundToPx()
    val wide = limits.maxWidth
    val high = limits.maxHeight
    val below = high - at.bottom.roundToInt() - gap - edge
    val above = at.top.roundToInt() - gap - edge
    val most = if (over) high - 2 * edge else maxOf(below, above, high / 2).coerceAtMost(high - 2 * edge)
    val placed = items.map { it.measure(Constraints(maxWidth = (wide - 2 * edge).coerceAtLeast(0), maxHeight = most.coerceAtLeast(0))) }
    layout(wide, high) {
        for (item in placed) {
            val left = if (at.left + item.width > wide - edge) at.right.roundToInt() - item.width else at.left.roundToInt()
            val top = when {
                item.height <= below -> at.bottom.roundToInt() + gap
                item.height <= above -> at.top.roundToInt() - gap - item.height
                else -> high - edge - item.height
            }
            item.place(left.coerceIn(edge, maxOf(edge, wide - edge - item.width)), top.coerceAtLeast(edge))
        }
    }
}

@Composable
fun Popover(modifier: Modifier = Modifier, pad: Dp = s(1), corner: Dp = Round.lg, content: @Composable ColumnScope.() -> Unit) {
    val scroll = rememberScrollState()
    Column(
        modifier.rise(Rise.Mid, corner).panel(C.popover, C.border, corner).fadingBar(scroll).verticalScroll(scroll).padding(pad),
        content = content,
    )
}

@Composable
fun Choices(items: List<Choice>, layer: MenuLayer) {
    val layers = LocalLayers.current
    val checks = items.any { it.checked != null }
    val icons = items.any { it.icon.isNotEmpty() || it.face != null }
    Popover(Modifier.width(IntrinsicSize.Max).widthIn(rem(8), rem(20)), corner = Round.md) {
        for ((index, item) in items.withIndex()) key(index) {
            when (item.kind) {
                "line" -> Box(Modifier.fillMaxWidth().padding(vertical = 3.dp).height(1.dp).background(C.border))
                "heading" -> Quiet(item.label, Modifier.padding(horizontal = s(2), vertical = s(1)))
                else -> Option(item, checks, icons) { bounds ->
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
private fun Option(item: Choice, checks: Boolean, icons: Boolean, run: (Rect) -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val color = if (item.danger) C.danger else C.popoverText
    Row(
        Modifier.fillMaxWidth().keep { bounds = it }.press("menu:${item.label}", active = C.accent, corner = minOf(8.dp, Round.md)) { run(bounds) }
            .heightIn(min = maxOf(rem(1.625f), 38.dp)).padding(horizontal = s(2)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        val led = checks && item.checked == null
        if (checks) Box(Modifier.width(rem(.875f))) {
            if (item.checked == true) Icon("check", size = rem(.875f), tint = color)
            else if (led && item.icon.isNotEmpty()) Icon(item.icon, size = rem(.875f), tint = item.tint ?: color)
        }
        if (icons && !led) Box(Modifier.width(rem(1.125f)), contentAlignment = Alignment.Center) {
            if (item.face != null) Speaker(item.face, rem(1.125f))
            else if (item.icon.isNotEmpty()) Icon(item.icon, size = rem(1), tint = item.tint ?: color)
        }
        Txt(item.label, Modifier.weight(1f), color = color, lines = 1)
        if (item.kind == "main") MainStar()
        if (item.menu != null) Icon("chevron-right", size = rem(.75f), tint = C.mutedText)
    }
}

fun Modifier.keep(change: (Rect) -> Unit): Modifier = onGloballyPositioned { change(it.boundsInRoot()) }

@Composable
private fun Bubble(tip: Tip) = Anchored(tip.at) {
    Box(Modifier.rise(Rise.Low, Round.md).panel(C.popover, C.border, Round.md).padding(horizontal = s(2), vertical = s(1))) {
        Txt(tip.text, size = Size.XS, color = C.popoverText, lines = 1)
    }
}

@Composable
private fun BoxScope.Toast(notice: Notice, layers: Layers) {
    val fill = if (notice.danger) C.danger else C.primary
    val text = if (notice.danger) C.dangerText else C.primaryText
    Row(
        Modifier.align(Alignment.BottomCenter).safeDrawingPadding().padding(horizontal = s(4), vertical = s(4))
            .rise(Rise.Mid, Round.md).clip(RoundedCornerShape(Round.md)).background(fill)
            .pointerInput(notice) { detectTapGestures { layers.hush() } }
            .testTag("toast").padding(horizontal = s(3), vertical = s(2)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Txt(notice.text, Modifier.weight(1f, fill = false), color = text)
        notice.undo?.let { undo ->
            Box(
                Modifier.size(s(7)).press("undo", "元に戻す", active = text.copy(alpha = .2f), corner = Round.md) { layers.hush(); undo() },
                contentAlignment = Alignment.Center,
            ) { Icon("undo-2", size = rem(1), tint = text) }
        }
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

private fun Modifier.bar(moving: Boolean, place: () -> Pair<Float, Float>?): Modifier = composed {
    val shown = remember { Animatable(0f) }
    LaunchedEffect(moving) {
        if (moving) shown.animateTo(1f, tween(100))
        else {
            delay(700)
            shown.animateTo(0f, tween(250))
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
