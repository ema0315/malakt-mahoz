package app.malakt.mobile

import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.layout.Layout
import android.content.Context
import android.graphics.Paint
import android.view.ContextThemeWrapper
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.toRect
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.*
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.offset
import kotlinx.coroutines.delay
import org.json.JSONObject

val LocalLeading = compositionLocalOf { 1.618f }
val Quint = CubicBezierEasing(.22f, 1f, .36f, 1f)
val HEADER get() = u(46)
val ROW get() = u(60) * Look.rows

@Composable
fun style(
    size: Float = Size.SM,
    color: Color = ink(),
    bold: Boolean = false,
    mono: Boolean = false,
    strike: Boolean = false,
    align: TextAlign = TextAlign.Unspecified,
    leading: Float = 1.618f,
): TextStyle = TextStyle(
    color = color,
    fontSize = with(LocalDensity.current) { (if (LocalSnug.current) rem(size) else letters(size)).toSp() },
    fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal,
    fontFamily = if (mono) Look.mono else Look.family,
    textDecoration = if (strike) TextDecoration.LineThrough else null,
    shadow = LocalHalo.current,
    localeList = Words.script,
    textAlign = align,
    lineHeight = leading.em,
    lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
    platformStyle = PlatformTextStyle(includeFontPadding = false),
)

@Composable
fun Txt(
    text: String,
    modifier: Modifier = Modifier,
    size: Float = Size.SM,
    color: Color = ink(),
    bold: Boolean = false,
    mono: Boolean = false,
    strike: Boolean = false,
    lines: Int = Int.MAX_VALUE,
    align: TextAlign = TextAlign.Unspecified,
    leading: Float = LocalLeading.current,
) {
    val most = if (grows()) Int.MAX_VALUE else lines
    BasicText(text, modifier, style(size, color, bold, mono, strike, align, leading), overflow = TextOverflow.Ellipsis, maxLines = most, softWrap = most != 1)
}

@Composable
fun Quiet(text: String, modifier: Modifier = Modifier, size: Float = Size.XS, lines: Int = Int.MAX_VALUE) =
    Txt(text, modifier, size, C.mutedText, lines = lines)

enum class Rise(vararg val layers: FloatArray) {
    Low(floatArrayOf(1f, 3f, 0f, .10f), floatArrayOf(1f, 2f, -1f, .08f)),
    Mid(floatArrayOf(4f, 10f, -2f, .12f), floatArrayOf(2f, 4f, -2f, .08f)),
    High(floatArrayOf(12f, 28f, -6f, .20f), floatArrayOf(4f, 10f, -4f, .12f)),
}

fun Modifier.rise(level: Rise, corner: Dp): Modifier = drawBehind {
    val dark = Look.dark
    val radius = corner.toPx()
    val hole = Path().apply { addRoundRect(RoundRect(size.toRect(), CornerRadiusOf(radius))) }
    clipPath(hole, ClipOp.Difference) {
        for ((y, blur, spread, strength) in level.layers) {
            val alpha = if (dark) (strength * 4.5f).coerceAtMost(.9f) else strength
            val paint = Paint(Paint.ANTI_ALIAS_FLAG)
            paint.color = android.graphics.Color.BLACK
            val sigma = blur.dp.toPx() / 2f
            val far = 10_000f
            paint.setShadowLayer(((sigma - .5f) / .57735f).coerceAtLeast(.1f), far, y.dp.toPx(), Color.Black.copy(alpha = alpha).toArgb())
            val grow = spread.dp.toPx()
            drawIntoCanvas {
                it.nativeCanvas.drawRoundRect(
                    -grow - far, -grow, size.width + grow - far, size.height + grow,
                    (radius + grow).coerceAtLeast(0f), (radius + grow).coerceAtLeast(0f), paint,
                )
            }
        }
    }
}

private fun CornerRadiusOf(radius: Float) = androidx.compose.ui.geometry.CornerRadius(radius, radius)

fun Modifier.foot(): Modifier = composed { windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom)) }

fun Modifier.clearOfKeys(): Modifier = composed { windowInsetsPadding(WindowInsets.ime.union(WindowInsets.tappableElement).only(WindowInsetsSides.Bottom)) }

fun LazyListScope.foot() = item("foot") { Spacer(Modifier.foot()) }

fun Context.toned(dark: Boolean): Context =
    ContextThemeWrapper(this, if (dark) android.R.style.Theme_Material_NoActionBar else android.R.style.Theme_Material_Light_NoActionBar)

fun Modifier.edge(width: Dp, color: Color, shape: Shape): Modifier = border(width, color, shape).padding(width)

fun Modifier.spill(more: Dp): Modifier = layout { item, limits ->
    val wide = item.measure(if (limits.hasBoundedWidth) limits.copy(maxWidth = limits.maxWidth + more.roundToPx()) else limits)
    layout(minOf(wide.width, limits.maxWidth), wide.height) { wide.place(0, 0) }
}

fun Modifier.bleed(side: Dp): Modifier = layout { item, limits ->
    val more = side.roundToPx()
    val placed = item.measure(limits.offset(horizontal = 2 * more))
    layout((placed.width - 2 * more).coerceAtLeast(0), placed.height) { placed.place(-more, 0) }
}

fun Modifier.panel(fill: Color, line: Color?, corner: Dp): Modifier {
    val shape = RoundedCornerShape(corner)
    val filled = clip(shape).background(fill)
    return if (line == null) filled else filled.edge(1.dp, line, shape)
}

fun Modifier.framedBox(fill: Color = C.popover, corner: Dp = Round.lg): Modifier =
    (if (Look.scene.isEmpty()) rise(Rise.Low, corner) else this).panel(fill, C.border, corner)

fun Modifier.bottomLine(color: Color = C.border): Modifier = drawBehind {
    drawRect(color, Offset(0f, size.height - 1.dp.toPx()), androidx.compose.ui.geometry.Size(size.width, 1.dp.toPx()))
}.padding(bottom = 1.dp)

fun Modifier.topLine(color: Color = C.border): Modifier = drawBehind {
    drawRect(color, Offset.Zero, androidx.compose.ui.geometry.Size(size.width, 1.dp.toPx()))
}.padding(top = 1.dp)

fun Modifier.leftLine(width: Dp = 1.dp, color: Color = C.border): Modifier = drawBehind {
    drawRect(color, Offset.Zero, androidx.compose.ui.geometry.Size(width.toPx(), size.height))
}.padding(start = width)

fun Modifier.dashed(color: Color, corner: Dp): Modifier = drawBehind {
    val line = 1.dp.toPx()
    drawRoundRect(
        color, Offset(line / 2, line / 2),
        androidx.compose.ui.geometry.Size(size.width - line, size.height - line), CornerRadiusOf(corner.toPx()),
        androidx.compose.ui.graphics.drawscope.Stroke(line, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 3.dp.toPx()))),
    )
}.padding(1.dp)

@OptIn(ExperimentalFoundationApi::class)
fun Modifier.tap(
    source: MutableInteractionSource? = null,
    enabled: Boolean = true,
    tag: String = "",
    label: String = "",
    hold: (() -> Unit)? = null,
    more: String = tr("メニュー"),
    role: Role = Role.Button,
    run: () -> Unit,
): Modifier = composed {
    val own = source ?: remember { MutableInteractionSource() }
    val named = if (label.isEmpty()) this else semantics { contentDescription = label }
    val tagged = if (tag.isEmpty()) named else named.testTag(tag)
    tagged.combinedClickable(own, null, enabled, role = role, onLongClickLabel = more.ifEmpty { null }, onLongClick = hold, onClick = run)
}

fun pressed(on: Boolean, base: Color, active: Color): Brush {
    if (!on) return SolidColor(base)
    return when (Look.feel) {
        "glass" -> Brush.verticalGradient(listOf(C.foreground.copy(alpha = .06f).compositeOver(base), C.foreground.copy(alpha = .16f).compositeOver(base)))
        "crisp" -> SolidColor(C.foreground.copy(alpha = .16f).compositeOver(base))
        "tint" -> SolidColor(C.primary.copy(alpha = .28f).compositeOver(base))
        else -> SolidColor(active)
    }
}

fun Modifier.press(
    tag: String = "",
    label: String = "",
    enabled: Boolean = true,
    base: Color = Color.Transparent,
    active: Color = C.accent,
    corner: Dp = 0.dp,
    hold: (() -> Unit)? = null,
    more: String = tr("メニュー"),
    role: Role = Role.Button,
    run: () -> Unit,
): Modifier = composed {
    val source = remember { MutableInteractionSource() }
    val down by source.collectIsPressedAsState()
    clip(RoundedCornerShape(corner)).background(pressed(down, base, active)).tap(source, enabled, tag, label, hold, more, role, run)
}

private const val FIRST_REPEAT = 400L
private const val NEXT_REPEAT = 50L

fun Modifier.key(tag: String, label: String, base: Color, active: Color, repeats: Boolean, run: () -> Unit): Modifier = composed {
    var down by remember { mutableStateOf(false) }
    val now by rememberUpdatedState(run)
    clip(RoundedCornerShape(Round.md)).background(pressed(down, base, active)).testTag(tag)
        .semantics(mergeDescendants = true) {
            if (label.isNotEmpty()) contentDescription = label
            role = Role.Button
            onClick { now(); true }
        }
        .pointerInput(repeats) {
            awaitEachGesture {
                awaitFirstDown()
                down = true
                try {
                    now()
                    var rest = FIRST_REPEAT
                    while (repeats && withTimeoutOrNull(rest) { waitForUpOrCancellation(); true } == null) {
                        now()
                        rest = NEXT_REPEAT
                    }
                    if (!repeats) waitForUpOrCancellation()
                } finally { down = false }
            }
        }
}

fun Modifier.folds(open: Boolean) = semantics { stateDescription = if (open) tr("開いている") else tr("閉じている") }

fun Modifier.flips(on: Boolean) = semantics { toggleableState = ToggleableState(on) }

fun Modifier.heads() = semantics { heading() }

fun Modifier.cell(hugs: Boolean) = layout { inner, limits ->
    val least = TOUCH.roundToPx()
    val shown = inner.measure(limits.copy(minWidth = if (hugs) 0 else limits.minWidth, minHeight = 0))
    val wide = limits.constrainWidth(maxOf(shown.width, least))
    val high = limits.constrainHeight(maxOf(shown.height, least))
    layout(wide, high) { shown.place((wide - shown.width) / 2, (high - shown.height) / 2) }
}

enum class Fill { Ghost, Framed, Primary, Success, Danger, DangerFramed }
enum class Big(val height: Float, val side: Float, val gap: Float, val icon: Float, val text: Float) {
    XS(22f / 17.6f, .25f, .25f, .75f, Size.XS),
    S(1.5f, .5f, .25f, .875f, Size.SM),
    M(2f, .625f, .5f, 1f, Size.SM),
    L(2f, .75f, .5f, 1.5f, Size.BASE);

    val margin get() = maxOf(0.dp, (TOUCH - grip(rem(height))) / 2)
}

class Coat(val fill: Color, val line: Color?, val text: Color, val active: Color, val activeText: Color)

fun coat(fill: Fill): Coat = when (fill) {
    Fill.Ghost -> Coat(Color.Transparent, null, C.secondaryText, C.pressed, C.accentText)
    Fill.Framed -> Coat(C.background, C.border, C.foreground, C.pressed, C.foreground)
    Fill.Primary -> Coat(C.primary, C.primary, C.primaryText, C.primaryPressed, C.primaryText)
    Fill.Success -> Coat(C.success, C.success, C.successText, C.successPressed, C.successText)
    Fill.Danger -> Coat(C.danger, C.danger, C.dangerText, C.dangerPressed, C.dangerText)
    Fill.DangerFramed -> Coat(C.background, C.danger.copy(alpha = .4f), C.danger, C.dangerPressed, C.dangerText)
}

val faint get() = C.faint

private fun resting(fill: Fill): Coat {
    val coat = coat(fill)
    val back = when (fill) {
        Fill.Ghost -> Color.Transparent
        Fill.Framed, Fill.DangerFramed -> coat.fill.copy(alpha = coat.fill.alpha * .5f)
        else -> coat.fill.copy(alpha = coat.fill.alpha * .15f)
    }
    val line = if (fill == Fill.Framed || fill == Fill.DangerFramed) coat.line?.copy(alpha = coat.line.alpha * .5f) else null
    return Coat(back, line, faint, back, faint)
}

private const val TICKED = 1200L

@Composable
fun Btn(
    label: String = "",
    icon: String = "",
    modifier: Modifier = Modifier,
    fill: Fill = Fill.Framed,
    size: Big = Big.M,
    tip: String = label,
    tag: String = tip,
    enabled: Boolean = true,
    busy: Boolean = false,
    whileBusy: Boolean = false,
    on: Boolean = false,
    corner: Dp = Round.md,
    bold: Boolean = false,
    tint: Color? = null,
    more: Boolean = false,
    place: ((Rect) -> Unit)? = null,
    start: Boolean = false,
    wraps: Boolean = false,
    hold: ((Rect) -> Unit)? = null,
    ticks: Boolean = false,
    run: () -> Unit,
) {
    val source = remember { MutableInteractionSource() }
    val down by source.collectIsPressedAsState()
    val whole = wraps || LocalFooted.current
    var presses by remember { mutableIntStateOf(0) }
    var ticked by remember { mutableStateOf(false) }
    LaunchedEffect(presses) {
        if (ticked) {
            delay(TICKED)
            ticked = false
        }
    }
    val off = !enabled && !busy
    val coat = if (off) resting(fill) else coat(fill)
    val layers = LocalLayers.current
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val high = grip(rem(size.height))
    val square = label.isEmpty() && !more
    val raised = !off && (fill == Fill.Framed || fill == Fill.DangerFramed)
    val color = if (down) coat.activeText else tint?.takeIf { !off } ?: coat.text
    val back = if (on && fill == Fill.Ghost) C.secondary else coat.fill
    val edge = if (fill == Fill.Framed || fill == Fill.DangerFramed) 1.dp else 0.dp
    Box(
        modifier.alpha(if (busy) .8f else 1f)
            .then(if (on) Modifier.semantics { selected = true } else Modifier)
            .then(if (ticked) Modifier.semantics { stateDescription = tr("完了") } else Modifier)
            .onGloballyPositioned { bounds = it.boundsInRoot() }
            .tap(source, enabled && (!busy || whileBusy), tag, if (label.isEmpty()) tip else "", { hold?.invoke(bounds) ?: layers.tip(tip, bounds) }, if (hold == null) "" else tr("メニュー")) {
                if (ticks) {
                    ticked = true
                    presses++
                }
                place?.invoke(bounds); run()
            }
            .cell(square)
            .then(if (raised && Look.scene.isEmpty()) Modifier.rise(Rise.Low, corner) else Modifier)
            .heightIn(min = high)
            .then(if (square) Modifier.width(high) else Modifier)
            .clip(RoundedCornerShape(corner))
            .background(pressed(down, back, coat.active))
            .then(coat.line?.let { Modifier.border(1.dp, it, RoundedCornerShape(corner)) } ?: Modifier)
            .then(if (square) Modifier else Modifier.padding(horizontal = rem(size.side) + edge, vertical = if (whole) s(1) + edge else if (size == Big.XS) 1.dp else 2.dp)),
        contentAlignment = if (start) Alignment.CenterStart else Alignment.Center,
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(rem(size.gap)), verticalAlignment = Alignment.CenterVertically) {
            if (busy) Spinner(grip(rem(size.icon)), color)
            else if (icon.isNotEmpty()) Icon(if (ticked) "check" else icon, size = grip(rem(size.icon)), tint = color)
            if (label.isNotEmpty()) {
                Txt(label, if (start || more || whole) Modifier.weight(1f, fill = start) else Modifier, size.text, color, bold, lines = if (whole) Int.MAX_VALUE else 1, leading = 1.25f)
            }
            if (more) Icon("chevron-down", size = rem(.75f), tint = C.mutedText)
        }
    }
}

@Composable
fun Spinner(size: Dp = rem(1), color: Color = C.mutedText) {
    val turn by rememberInfiniteTransition(label = "").animateFloat(
        0f, 360f, infiniteRepeatable(tween(800, easing = LinearEasing)), label = "",
    )
    Icon("loader-circle", Modifier.rotate(turn), size, color)
}

@Composable
fun Chip(label: String, on: Boolean, modifier: Modifier = Modifier, icon: String = "", tag: String = "", tip: String = "", run: () -> Unit) {
    val base = if (on) C.primary else Color.Transparent
    val text = if (on) C.primaryText else ink()
    val layers = LocalLayers.current
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        modifier.keep { bounds = it }
            .press(tag, "", true, base, if (on) C.primaryPressed else C.pressed, Round.md, if (tip.isEmpty()) null else ({ layers.tip(tip, bounds) }), "", run = run)
            .edge(1.dp, if (on) C.primary else C.border, RoundedCornerShape(Round.md))
            .semantics { selected = on }
            .padding(horizontal = s(2), vertical = s(.5f)),
        Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
    ) {
        if (icon.isNotEmpty()) Icon(icon, size = rem(.875f), tint = text)
        Txt(label, color = text, lines = 1)
    }
}

@Composable
fun Pill(label: String, on: Boolean, enabled: Boolean = true, tag: String = "", run: () -> Unit) {
    Box(
        Modifier.alpha(if (enabled) 1f else .5f).heightIn(min = s(7))
            .press(tag, "", enabled, if (on) C.accent else C.background, C.pressed, 99.dp, null, run = run)
            .edge(1.dp, if (on) C.primary else C.border, CircleShape)
            .semantics { selected = on }
            .padding(horizontal = s(2), vertical = s(1)),
        contentAlignment = Alignment.Center,
    ) { Txt(label, size = Size.XS, color = if (on) C.accentText else ink(), bold = on, lines = 1) }
}

@Composable
fun Avatar(face: JSONObject, size: Dp = rem(1.5f), modifier: Modifier = Modifier) {
    val icon = face.text("icon")
    Box(
        modifier.size(size).clip(CircleShape).background(if (icon.isEmpty()) C.secondary else C.muted),
        contentAlignment = Alignment.Center,
    ) {
        if (icon.isEmpty()) Snug { Txt(face.text("initial"), size = size.value / Look.rem * .5f, bold = true, lines = 1, leading = 1.25f) }
        else Icon(icon, size = size * .6f, tint = C.mutedText)
    }
}

@Composable
fun Face(face: JSONObject, size: Dp, modifier: Modifier = Modifier, busy: Boolean = false, round: Boolean = true) {
    val icon = face.text("icon")
    val color = tint(face.text("tint"), C.foreground)
    val ground = if (face.text("tint").isEmpty()) C.muted else color.copy(alpha = .16f)
    val sway = if (busy && !Look.still) {
        val at by rememberInfiniteTransition(label = "").animateFloat(
            -1f, 1f, infiniteRepeatable(tween(700, easing = CubicBezierEasing(.45f, 0f, .55f, 1f)), RepeatMode.Reverse), label = "",
        )
        at
    } else 0f
    Box(modifier.size(size).offset(y = size * .12f * sway)) {
        if (icon.startsWith("custom")) Icon(icon, size = size, round = true)
        else Box(Modifier.size(size).clip(CircleShape).background(if (round) ground else Color.Transparent), contentAlignment = Alignment.Center) {
            Icon(icon, size = if (round) size * .6f else size, tint = color)
        }
        if (face.optBoolean("main")) Badge(size)
    }
}

@Composable
private fun BoxScope.Badge(size: Dp) {
    val star = maxOf(size * .5f, 15.dp)
    Box(
        Modifier.align(Alignment.BottomEnd).offset(star * .25f, star * .2f).size(star),
        contentAlignment = Alignment.Center,
    ) {
        Icon("star-filled", size = star * 1.05f, tint = C.background)
        Icon("star-filled", size = star * .72f, tint = Star)
    }
}

val Star = Color(0xfff5a623)

@Composable
fun MainStar(size: Dp = s(3)) = Icon("star-filled", size = size, tint = Star)

@Composable
fun Speaker(face: JSONObject, size: Dp, modifier: Modifier = Modifier, busy: Boolean = false) =
    if (face.has("motion")) Face(face, size, modifier, busy) else Avatar(face, size, modifier)

@Composable
fun StatusBadge(status: JSONObject, modifier: Modifier = Modifier) {
    val color = C.tone(status.text("tone"))
    Row(
        modifier.clip(CircleShape).background(C.background).edge(1.dp, C.border, CircleShape)
            .padding(horizontal = s(2), vertical = s(.5f)),
        Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
    ) {
        Icon(status.text("icon"), size = rem(.75f), tint = color)
        Txt(status.text("label"), size = Size.XS, bold = true, lines = 1)
    }
}

@Composable
fun PriorityLabel(priority: JSONObject) {
    val color = C.tone(priority.text("tone"))
    val text = if (priority.text("tone") == "muted") C.mutedText else ink()
    Row(horizontalArrangement = Arrangement.spacedBy(s(1.5f)), verticalAlignment = Alignment.CenterVertically) {
        if (priority.has("icon")) Icon(priority.text("icon"), size = rem(.875f), tint = color)
        Txt(priority.text("label"), color = text, lines = 1)
    }
}

fun badgeHeight(small: Boolean, snug: Boolean): Dp {
    val size = if (small) .6875f else .75f
    return maxOf(rem(if (small) 1.125f else 1.25f), (if (snug) rem(size) else letters(size)) * 1.25f)
}

@Composable
fun Count(value: Int, modifier: Modifier = Modifier, small: Boolean = false) {
    if (value <= 0) return
    val high = badgeHeight(small, LocalSnug.current)
    Box(
        modifier.height(high).widthIn(min = high).clip(CircleShape).background(C.danger)
            .padding(horizontal = rem(if (small) .25f else .375f)),
        contentAlignment = Alignment.Center,
    ) {
        Txt(if (value > 99) "99+" else "$value", size = if (small) .6875f else .75f, color = C.dangerText, bold = true, lines = 1, leading = 1.25f)
    }
}

@Composable
fun Percent(value: Int, width: Dp, modifier: Modifier = Modifier) {
    val at by animateFloatAsState(value / 100f, tween(Look.span(200), easing = Quint), label = "")
    Box(modifier.size(width, u(6)).clip(CircleShape).background(C.muted)) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(at.coerceIn(0f, 1f)).clip(CircleShape).background(C.primary))
    }
}

@Composable
fun Check(on: Boolean, modifier: Modifier = Modifier, tip: String = "", tag: String = tip, small: Boolean = false, change: () -> Unit) {
    val box = rem(if (small) .875f else 1f)
    Box(
        modifier.size(box).requiredSize(maxOf(box, 36.dp))
            .flips(on)
            .tap(tag = tag, label = tip, role = Role.Checkbox, run = change),
        contentAlignment = Alignment.Center,
    ) { Tick(on, box) }
}

@Composable
fun Tick(on: Boolean, box: Dp = rem(1)) {
    val show by animateFloatAsState(if (on) 1f else 0f, tween(Look.span(120), easing = Quint), label = "")
    val shape = RoundedCornerShape(minOf(4.dp, Round.md))
    Box(
        Modifier.size(box).clip(shape).background(if (on) C.primary else C.field)
            .border(1.dp, if (on) C.primary else C.input, shape),
        contentAlignment = Alignment.Center,
    ) { if (show > 0f) Icon("check", Modifier.alpha(show), box * .75f, C.primaryText) }
}

@Composable
fun Toggle(on: Boolean, modifier: Modifier = Modifier, enabled: Boolean = true, tip: String = "", tag: String = tip, change: (Boolean) -> Unit) {
    val at by animateFloatAsState(if (on) 1f else 0f, tween(Look.span(150), easing = Quint), label = "")
    Box(
        modifier.alpha(if (enabled) 1f else .5f).size(36.dp, 28.dp)
            .flips(on)
            .tap(enabled = enabled, tag = tag, label = tip, role = Role.Switch) { change(!on) },
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(Modifier.size(36.dp, 20.dp).clip(CircleShape).background(lerp(C.switch, C.primary, at)))
        Box(Modifier.offset(x = 2.dp + 16.dp * at).size(16.dp).clip(CircleShape).background(C.background))
    }
}

@Composable
fun OnOff(on: Boolean, tip: String = "", tag: String = tip, enabled: Boolean = true, change: (Boolean) -> Unit) =
    Row(horizontalArrangement = Arrangement.spacedBy(s(2)), verticalAlignment = Alignment.CenterVertically) {
        Txt(if (on) tr("オン") else tr("オフ"), Modifier.clearAndSetSemantics {}, color = if (on) ink() else C.mutedText, lines = 1)
        Toggle(on, enabled = enabled, tip = tip, tag = tag, change = change)
    }

@Composable
fun Entry(
    value: String,
    change: (String) -> Unit,
    modifier: Modifier = Modifier,
    hint: String = "",
    tip: String = hint,
    tag: String = tip,
    icon: String = "",
    small: Boolean = false,
    clear: Boolean = false,
    secret: Boolean = false,
    mono: Boolean = false,
    enabled: Boolean = true,
    focus: FocusRequester? = null,
    all: Boolean = false,
    head: Boolean = false,
    kind: KeyboardType = KeyboardType.Text,
    action: ImeAction = ImeAction.Done,
    lines: Int = 1,
    most: Int = if (lines > 1) Int.MAX_VALUE else 1,
    bare: Boolean = false,
    size: Float = Size.SM,
    bold: Boolean = false,
    middle: Boolean = false,
    leave: (() -> Unit)? = null,
    done: (() -> Unit)? = null,
) {
    var field by remember { mutableStateOf(TextFieldValue(value, if (all) TextRange(0, value.length) else TextRange(value.length))) }
    if (field.text != value) field = field.copy(text = value, selection = TextRange(value.length))
    Field(
        field, { field = it; if (it.text != value) change(it.text) }, modifier, hint, tip, tag, icon, small, clear, secret, mono,
        enabled, focus, kind, action, lines, most, bare, size, bold, middle, head, leave, done,
    )
}

@Composable
fun Field(
    field: TextFieldValue,
    change: (TextFieldValue) -> Unit,
    modifier: Modifier = Modifier,
    hint: String = "",
    tip: String = hint,
    tag: String = tip,
    icon: String = "",
    small: Boolean = false,
    clear: Boolean = false,
    secret: Boolean = false,
    mono: Boolean = false,
    enabled: Boolean = true,
    focus: FocusRequester? = null,
    kind: KeyboardType = KeyboardType.Text,
    action: ImeAction = ImeAction.Done,
    lines: Int = 1,
    most: Int = if (lines > 1) Int.MAX_VALUE else 1,
    bare: Boolean = false,
    size: Float = Size.SM,
    bold: Boolean = false,
    middle: Boolean = false,
    head: Boolean = false,
    leave: (() -> Unit)? = null,
    done: (() -> Unit)? = null,
) {
    var lit by remember { mutableStateOf(false) }
    val focuses = LocalFocusManager.current
    val shape = RoundedCornerShape(Round.md)
    val single = most == 1
    val high = if (small) rem(1.5f) else rem(2)
    val side = if (bare) 0.dp else rem(if (small) .5f else .625f)
    val frame = if (bare) Modifier.heightIn(min = if (clear) TOUCH else 0.dp) else Modifier.heightIn(min = if (clear) maxOf(high, TOUCH) else high).clip(shape).background(C.field)
        .border(1.dp, if (lit) C.ring else C.input, shape)
    Row(modifier.alpha(if (enabled) 1f else .5f).then(frame).padding(start = side), verticalAlignment = if (single) Alignment.CenterVertically else Alignment.Top) {
        if (icon.isNotEmpty()) {
            Icon(icon, size = rem(.875f), tint = C.foreground)
            Spacer(Modifier.width(s(1.5f)))
        }
        val text = style(size, C.foreground, bold, mono, leading = if (single) 1.618f else 1.25f / size).let { if (middle) it.copy(textAlign = TextAlign.Center) else it }
        BasicTextField(
            if (head && !lit) field.copy(selection = TextRange.Zero) else field,
            change,
            Modifier.weight(1f).then(focus?.let { Modifier.focusRequester(it) } ?: Modifier)
                .onFocusChanged {
                    if (lit && !it.isFocused) leave?.invoke()
                    lit = it.isFocused
                }
                .semantics { if (tip.isNotEmpty()) contentDescription = tip }.testTag(tag),
            enabled,
            textStyle = text,
            keyboardOptions = KeyboardOptions(
                autoCorrectEnabled = if (mono) false else null,
                keyboardType = if (secret) KeyboardType.Password else kind,
                imeAction = if (single) action else ImeAction.Default,
            ),
            keyboardActions = KeyboardActions { done?.invoke() ?: focuses.clearFocus() },
            singleLine = single,
            minLines = lines,
            maxLines = most,
            visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
            cursorBrush = SolidColor(C.foreground),
            decorationBox = { inner ->
                Box(Modifier.padding(vertical = if (single || bare) 0.dp else s(1.5f)), contentAlignment = if (middle) Alignment.TopCenter else Alignment.TopStart) {
                    if (field.text.isEmpty() && hint.isNotEmpty()) BasicText(hint, style = text.copy(color = C.mutedText), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    inner()
                }
            },
        )
        if (clear && field.text.isNotEmpty()) RemoveX(tr("{name} を消す", "name" to tip)) { change(TextFieldValue("")) } else Spacer(Modifier.width(side))
    }
}

@Composable
fun RemoveX(tip: String, tag: String = tip, run: () -> Unit) =
    Btn(icon = "x", fill = Fill.Ghost, size = Big.XS, tip = tip, tag = tag, corner = 99.dp, tint = C.mutedText, run = run)

@Composable
fun FieldLabel(text: String, modifier: Modifier = Modifier) = Txt(text, modifier.heads(), Size.XS, C.mutedText, bold = true)

@Composable
fun Card(modifier: Modifier = Modifier, pad: Dp = s(4), gap: Dp = s(2), content: @Composable ColumnScope.() -> Unit) =
    Column(modifier.fillMaxWidth().framedBox().padding(pad), Arrangement.spacedBy(gap), content = content)

@Composable
fun RowScope.Push() = Spacer(Modifier.weight(1f))

@Composable
fun Line(modifier: Modifier = Modifier, gap: Dp = s(2), content: @Composable RowScope.() -> Unit) =
    Row(modifier, Arrangement.spacedBy(gap), Alignment.CenterVertically, content)

@Composable
fun Cluster(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) =
    Row(modifier.framedBox(glass(C.popover), 99.dp).padding(horizontal = s(1)), verticalAlignment = Alignment.CenterVertically, content = content)

@Composable
fun Ends(gap: Dp, lead: @Composable (Modifier) -> Unit, tail: @Composable () -> Unit) {
    if (grows()) Stack(Modifier.fillMaxWidth(), 0.dp) {
        lead(Modifier)
        tail()
    } else Line(Modifier.fillMaxWidth(), gap) {
        lead(Modifier.weight(1f))
        tail()
    }
}

@Composable
fun Stack(modifier: Modifier = Modifier, gap: Dp = s(2), content: @Composable ColumnScope.() -> Unit) =
    Column(modifier, Arrangement.spacedBy(gap), content = content)

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Wrap(modifier: Modifier = Modifier, gap: Dp = s(2), gapY: Dp = gap, end: Boolean = false, content: @Composable FlowRowScope.() -> Unit) =
    FlowRow(
        modifier, Arrangement.spacedBy(gap, if (end) Alignment.End else Alignment.Start), Arrangement.spacedBy(gapY),
        itemVerticalAlignment = Alignment.CenterVertically, content = content,
    )

@Composable
fun NavLink(
    label: String,
    icon: String = "",
    on: Boolean = false,
    count: Int = 0,
    modifier: Modifier = Modifier,
    tag: String = label,
    hold: (() -> Unit)? = null,
    run: () -> Unit,
) = Row(
    modifier.fillMaxWidth().semantics { selected = on }.press(tag, base = if (on) C.accent else Color.Transparent, active = C.sidebarAccent, corner = Round.md, hold = hold, run = run)
        .padding(horizontal = s(3), vertical = s(2)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    val color = if (on) C.accentText else C.foreground
    if (icon.isNotEmpty()) Icon(icon, size = u(14), tint = color)
    Txt(label, Modifier.weight(1f), color = color, lines = 1)
    Count(count)
}

@Composable
fun Evenly(gap: Dp, most: Int = 4, content: @Composable () -> Unit) {
    Layout(content, Modifier.fillMaxWidth()) { tiles, limits ->
        val widest = tiles.maxOfOrNull { it.maxIntrinsicWidth(Constraints.Infinity) } ?: 1
        val across = (limits.maxWidth / widest.coerceAtLeast(1)).coerceIn(1, most)
        val cell = limits.maxWidth / across
        val rows = tiles.map { it.measure(Constraints.fixedWidth(cell)) }.chunked(across)
        val heights = rows.map { row -> row.maxOf { it.height } }
        layout(limits.maxWidth, heights.sum() + gap.roundToPx() * (rows.size - 1).coerceAtLeast(0)) {
            var y = 0
            for ((line, row) in rows.withIndex()) {
                for ((column, tile) in row.withIndex()) tile.placeRelative(column * cell, y)
                y += heights[line] + gap.roundToPx()
            }
        }
    }
}
