package app.malakt.mobile

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.io.File
import java.util.UUID
import kotlin.math.ceil
import org.json.JSONArray
import org.json.JSONObject

val LocalCoated = staticCompositionLocalOf { false }

private fun shade(ink: Color) = (if (ink.luminance() > .6f) Color.Black else Color.White).copy(alpha = .18f)

@Composable
private fun faint() = if (LocalCoated.current) ink() else C.mutedText

@Composable
private fun Solid(content: @Composable () -> Unit) =
    if (LocalCoated.current) CompositionLocalProvider(LocalInk provides C.foreground, LocalCoated provides false, content = content) else content()

@Composable
private fun backing() = if (LocalCoated.current) Modifier.background(C.background, RoundedCornerShape(Round.md)) else Modifier

private val heads = listOf(
    Triple(1.8f, 1.25f, 1.1f), Triple(4f / 3f, 1.35f, 1.6f), Triple(17f / 15f, 1.35f, 1.4f),
    Triple(1f, 1.35f, 1.4f), Triple(14f / 15f, 1.35f, 1.4f), Triple(13f / 15f, 1.35f, 1.4f),
)
private val bullets = listOf("•", "◦", "▪", "‣", "⁃")
private const val HEAD_GAP = .35f
private const val PARAGRAPH = .75f
private const val CHIP = 320
private const val MONO = 13f / 17.6f

@Composable
fun Prose(m: Mobile, blocks: List<JSONObject>, modifier: Modifier = Modifier, size: Float = Size.SM, color: Color = ink(), wide: Boolean = true) =
    Ink(color) { Column(modifier) { Blocks(m, blocks, size, 0, false, wide) } }

@Composable
private fun Blocks(m: Mobile, blocks: List<JSONObject>, size: Float, depth: Int, item: Boolean, wide: Boolean = true) {
    val room = if (wide) Modifier.fillMaxWidth() else Modifier
    blocks.forEachIndexed { at, block ->
        val last = at == blocks.lastIndex
        val gap = if (last || item) 0.dp else rem(PARAGRAPH)
        when (block.text("k")) {
            "heading" -> Heading(m, block, size, depth, blocks.getOrNull(at - 1), last)
            "text" -> Spans(m, block.rows("spans"), style(size), room.padding(bottom = gap), wide)
            "quote" -> {
                val coated = LocalCoated.current
                val line = if (coated) ink().copy(alpha = .6f) else C.border
                val fill = if (coated) shade(ink()) else C.muted
                Ink(if (coated) ink() else C.mutedText) {
                    Column(
                        Modifier.padding(bottom = gap).then(room).clip(RoundedCornerShape(Round.md)).background(fill).leftLine(2.dp, line)
                            .padding(start = rem(size * .9f), end = rem(size * .6f), top = s(1), bottom = s(1)),
                    ) { Blocks(m, block.rows("blocks"), size, depth, false, wide) }
                }
            }
            "list" -> Column(Modifier.padding(bottom = gap).then(room)) { Items(m, block, size, depth, wide) }
            "code" -> Code(m, block.text("lang"), block.text("text"), Modifier.padding(bottom = gap))
            "table" -> Solid { Grid(m, block, size, Modifier.padding(bottom = gap)) }
            "image" -> Picture(m, block, Modifier.padding(bottom = gap))
            "rule" -> Box(Modifier.padding(vertical = rem(size * 1.6f)).fillMaxWidth().height(1.dp).background(if (LocalCoated.current) ink().copy(alpha = .6f) else C.border))
        }
    }
}

@Composable
private fun Heading(m: Mobile, block: JSONObject, size: Float, depth: Int, before: JSONObject?, last: Boolean) {
    val level = block.optInt("level", 1)
    val (scale, leading, section) = heads[(level - 1).coerceIn(heads.indices)]
    val big = size * scale
    val top = when {
        before == null || depth > 0 -> 0f
        before.text("k") == "heading" -> big * .25f
        before.text("k") == "rule" -> (big * section - size * 1.6f).coerceAtLeast(0f)
        else -> (big * section - PARAGRAPH).coerceAtLeast(0f)
    }
    val color = if (level >= 6) faint() else ink()
    Spans(
        m, block.rows("spans"), style(big, color, bold = true, leading = leading),
        Modifier.padding(top = rem(top), bottom = if (last) 0.dp else rem(big * HEAD_GAP)),
    )
}

@Composable
private fun Items(m: Mobile, list: JSONObject, size: Float, depth: Int, wide: Boolean) {
    val indent = rem(size * 1.4f)
    val start = if (list.isNull("start")) null else list.optInt("start", 1)
    list.rows("items").forEachIndexed { at, item ->
        val checked = if (item.has("checked")) item.optBoolean("checked") else null
        Row(Modifier.padding(top = if (at > 0) rem(size * .25f) else 0.dp)) {
            if (checked == null) Txt(marker(start, at, depth), Modifier.widthIn(min = indent).padding(end = indent * .3f), size, faint(), lines = 1, align = TextAlign.End)
            else Box(Modifier.padding(end = s(2)).height(letters(size) * 1.618f), contentAlignment = Alignment.Center) {
                val shape = RoundedCornerShape(4.dp)
                val coated = LocalCoated.current
                val filled = checked && !coated
                Box(
                    Modifier.size(rem(.9375f)).clip(shape).background(if (filled) C.link else Color.Transparent)
                        .border(1.5.dp, if (filled) C.link else faint(), shape),
                    contentAlignment = Alignment.Center,
                ) { if (checked) Icon("check", size = rem(.75f), tint = if (coated) ink() else C.background) }
            }
            Ink(if (checked == true && !LocalCoated.current) C.mutedText else ink()) { Column(Modifier.weight(1f, fill = wide)) { Blocks(m, item.rows("blocks"), size, depth + 1, true, wide) } }
        }
    }
}

private fun marker(start: Int?, at: Int, depth: Int): String {
    if (start == null) return bullets[depth.coerceAtMost(bullets.lastIndex)]
    var left = start + at
    if (depth == 0 || start == 0) return "$left."
    val first = if (depth == 1) 'A' else 'a'
    val letters = StringBuilder()
    while (left > 0) {
        left -= 1
        letters.append(first + left % 26)
        left /= 26
    }
    return letters.reverse().append('.').toString()
}

@Composable
fun Code(m: Mobile, lang: String, text: String, modifier: Modifier = Modifier) {
    val under = backing()
    Solid { Column(modifier.fillMaxWidth().then(under).panel(C.muted, C.border, Round.md)) {
    Row(Modifier.fillMaxWidth().background(C.border).heightIn(min = 28.dp).padding(start = s(4)), verticalAlignment = Alignment.CenterVertically) {
        Txt(lang, Modifier.weight(1f), Size.XS, color = C.mutedText, lines = 1)
        Btn(icon = "copy", fill = Fill.Ghost, size = Big.S, tip = tr("コピー")) { m.copy(text) }
    }
    Txt(text, Modifier.padding(start = s(4), end = s(4), top = 8.dp, bottom = 14.dp), MONO, mono = true, leading = 1.6f)
    } }
}

private class Laid(var text: TextLayoutResult? = null)

private fun Modifier.snug(laid: Laid) = layout { text, room ->
    val whole = text.measure(if (room.hasBoundedWidth) room.copy(minWidth = room.maxWidth) else room)
    val lines = laid.text
    val widest = if (lines == null) whole.width else ceil((0 until lines.lineCount).maxOf { lines.getLineRight(it) }).toInt()
    layout(widest.coerceIn(minOf(room.minWidth, whole.width), whole.width), whole.height) { whole.placeRelative(0, 0) }
}

@Composable
fun Spans(m: Mobile, spans: List<JSONObject>, look: TextStyle, modifier: Modifier = Modifier, wide: Boolean = true) {
    val sized = remember { Laid() }
    val chips = LinkedHashMap<String, InlineTextContent>()
    chips["side"] = InlineTextContent(with(LocalDensity.current) { Placeholder(4.dp.toSp(), 1.dp.toSp(), PlaceholderVerticalAlign.Center) }) { }
    val marks = ArrayList<IntRange>()
    var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val most = minOf(CHIP, LocalConfiguration.current.screenWidthDp - 96).dp
    val code = SpanStyle(fontFamily = Look.mono, fontSize = look.fontSize * .93f)
    val coated = LocalCoated.current
    val tone = if (coated) look.color else C.link
    val behind = if (coated) look.color.copy(alpha = .22f) else C.accent
    val link = SpanStyle(color = tone, textDecoration = TextDecoration.Underline)
    val text = buildAnnotatedString {
        spans.forEachIndexed { at, span ->
            val chip = span.optJSONObject("chip")
            if (chip != null) {
                val name = chip.text("text")
                val high = with(density) { (look.fontSize * 1.618f).toDp() }
                val face = chip.optJSONObject("face")
                val sides = if (face != null) 2.dp + s(1) + (high - 4.dp) + s(1.5f) + (if (face.optBoolean("main")) s(4) else 0.dp) else s(3) + s(3.5f) + s(1) + 2.dp
                val wide = with(density) { measurer.measure(name, look, maxLines = 1).size.width.toDp() } + 1.dp
                val whole = minOf(sides + wide, most)
                chips["$at"] = InlineTextContent(with(density) { Placeholder(whole.toSp(), high.toSp(), PlaceholderVerticalAlign.Center) }) { ChipLook(m, chip, high, look) }
                appendInlineContent("$at", name)
                return@forEachIndexed
            }
            val url = span.text("u")
            if (span.optBoolean("c")) {
                appendInlineContent("side", "\u200B")
                marks += length until length + span.text("t").length
            }
            if (url.isNotEmpty()) pushLink(LinkAnnotation.Clickable(url, TextLinkStyles(link)) { m.browse(url) })
            withStyle(
                (if (span.optBoolean("c")) code else SpanStyle()).merge(SpanStyle(
                    fontWeight = if (span.optBoolean("b")) FontWeight.Bold else null,
                    fontStyle = if (span.optBoolean("i")) FontStyle.Italic else null,
                    textDecoration = if (span.optBoolean("s")) TextDecoration.LineThrough else null,
                )),
            ) { append(span.text("t")) }
            if (url.isNotEmpty()) pop()
            if (span.optBoolean("c")) appendInlineContent("side", "\u200B")
        }
    }
    val shape = if (wide) modifier else modifier.snug(sized)
    BasicText(
        text, shape.drawBehind { laid?.takeIf { it.layoutInput.text == text }?.let { underline(it, marks, behind) } }, look,
        onTextLayout = {
            sized.text = it
            laid = it
        },
        inlineContent = chips,
    )
}

private fun DrawScope.underline(laid: TextLayoutResult, marks: List<IntRange>, color: Color) {
    val side = 3.dp.toPx()
    val high = 7.dp.toPx()
    for (mark in marks) {
        if (mark.isEmpty()) continue
        for (line in laid.getLineForOffset(mark.first)..laid.getLineForOffset(mark.last)) {
            val from = maxOf(mark.first, laid.getLineStart(line))
            val to = minOf(mark.last, laid.getLineEnd(line, true) - 1)
            if (to < from) continue
            val left = laid.getBoundingBox(from).left - side
            val wide = laid.getBoundingBox(to).right + side - left
            drawRoundRect(color, Offset(left, laid.getLineBaseline(line) - side), androidx.compose.ui.geometry.Size(wide, high), CornerRadius(high / 2))
        }
    }
}

@Composable
private fun ChipLook(m: Mobile, chip: JSONObject, high: Dp, look: TextStyle) = Snug {
    val face = chip.optJSONObject("face")
    val size = with(LocalDensity.current) { look.fontSize.toDp().value / Look.rem }
    if (face != null) Row(
        Modifier.height(high).clip(CircleShape).background(C.primary.copy(alpha = .14f)).padding(start = 2.dp, end = s(1.5f)),
        Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
    ) {
        Speaker(JSONObject(face.toString()).put("main", false), high - 4.dp)
        Txt(chip.text("text"), Modifier.weight(1f, fill = false), size, lines = 1, leading = 1.25f)
        if (face.optBoolean("main")) MainStar()
    } else Row(
        Modifier.height(high).press("chip:${chip.text("text")}", base = C.background, corner = Round.md) { chip.optJSONObject("go")?.let { m.go(it) } }
            .edge(1.dp, C.border, RoundedCornerShape(Round.md)).padding(horizontal = s(1.5f)),
        Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
    ) {
        Icon(chip.text("icon"), size = s(3.5f), tint = tint(chip.text("tint"), ink()))
        Txt(chip.text("text"), Modifier.weight(1f, fill = false), size, lines = 1, leading = 1.25f)
    }
}

private fun JSONArray.lists() = List(length()) { getJSONArray(it) }
private fun JSONArray.objects() = List(length()) { getJSONObject(it) }

fun fit(natural: List<Float>, room: Float, floor: Float): List<Float> {
    val whole = natural.sum()
    if (whole <= room) return natural.map { it * room / whole }
    val least = natural.map { minOf(it, floor) }
    if (least.sum() >= room) return least
    var low = floor
    var high = natural.max()
    repeat(24) {
        val cap = (low + high) / 2
        if (natural.sumOf { minOf(it, cap).toDouble() } > room) high = cap else low = cap
    }
    return natural.map { minOf(it, low) }
}

@Composable
private fun Grid(m: Mobile, block: JSONObject, size: Float, modifier: Modifier) {
    val rows = block.getJSONArray("rows").lists().map { row -> row.lists().map { it.objects() } }
    val align = block.strings("align").map { if (it == "right") TextAlign.End else if (it == "center") TextAlign.Center else TextAlign.Start }
    val small = size * 14f / 15f
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val plain = style(small)
    val bold = style(small, bold = true)
    val natural = List(rows.maxOf { it.size }) { column ->
        rows.mapIndexed { at, row ->
            val text = row.getOrNull(column).orEmpty().joinToString("") { it.obj("chip").text("text").ifEmpty { it.text("t") } + if (it.has("chip")) "　　" else "" }
            with(density) { measurer.measure(text, if (at == 0) bold else plain).size.width.toDp().value }
        }.max() + 31f
    }
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val widths = fit(natural, maxWidth.value - 2f, 4f * Look.rem)
        val shape = RoundedCornerShape(Round.md)
        Column(Modifier.horizontalScroll(rememberScrollState()).clip(shape).background(C.background).edge(1.dp, C.border, shape)) {
            rows.forEachIndexed { at, row ->
                Row(Modifier.height(IntrinsicSize.Min).background(if (at == 0) C.muted else Color.Transparent).then(if (at < rows.lastIndex) Modifier.bottomLine() else Modifier)) {
                    widths.forEachIndexed { column, wide ->
                        Box(
                            Modifier.width(wide.dp).fillMaxHeight().then(if (column > 0) Modifier.leftLine() else Modifier).padding(horizontal = 15.dp, vertical = 7.dp),
                        ) {
                            Spans(m, row.getOrNull(column).orEmpty(), style(small, if (at == 0) C.mutedText else ink(), at == 0, align = align.getOrElse(column) { TextAlign.Start }), Modifier.fillMaxWidth())
                        }
                    }
                }
            }
        }
    }
}

object Pictures {
    private val kept = LinkedHashMap<String, ImageBitmap>()

    fun ready(id: String) = kept[id]

    suspend fun load(m: Mobile, id: String, ask: JSONObject = native("copy_file", "id" to id)): ImageBitmap? {
        kept[id]?.let { return it }
        val image = m.copied(ask) { file, _ -> offMain { read(file) } } ?: return null
        kept[id] = image
        return image
    }

    fun forget() = kept.clear()

    private fun read(file: File, most: Int = 1600): ImageBitmap? {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.path, size)
        var step = 1
        while (maxOf(size.outWidth, size.outHeight) / step > most) step *= 2
        return BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = step })?.asImageBitmap()
    }
}

@Composable
fun Picture(m: Mobile, block: JSONObject, modifier: Modifier = Modifier) {
    val id = block.text("file")
    if (id.isEmpty()) {
        Btn(block.text("alt").ifEmpty { block.text("url") }, "image", modifier, size = Big.S) { m.browse(block.text("url")) }
        return
    }
    var image by remember(id) { mutableStateOf(Pictures.ready(id)) }
    LaunchedEffect(id) {
        if (image == null) try { image = Pictures.load(m, id) }
        catch (cancelled: kotlinx.coroutines.CancellationException) { throw cancelled }
        catch (failure: Exception) { m.fail(failure.message ?: tr("画像を開けませんでした")) }
    }
    var bounds by remember { mutableStateOf(Rect.Zero) }
    image?.let {
        Image(
            it, block.text("alt"),
            modifier.widthIn(max = it.width.dp).keep { at -> bounds = at }.clip(RoundedCornerShape(Round.md)).tap(tag = "picture:$id", hold = { m.pictureMenu(bounds) { m.openFile(id, block.text("alt"), true) } }) { m.openFile(id, block.text("alt")) },
            contentScale = ContentScale.FillWidth,
        )
    }
}

fun Mobile.pictureMenu(at: Rect, open: () -> Unit) = layers.menu(at, listOf(Choice(tr("ほかのアプリで開く"), "external-link", run = open)), Corner.Free)

fun Mobile.openFile(id: String, name: String, choose: Boolean = false) = run {
    val folder = File(cache, "open").apply { mkdirs() }
    val file = File(File(folder, UUID.randomUUID().toString()).apply { mkdir() }, name.substringAfterLast('/').ifEmpty { "file" })
    send(native("copy_file", "id" to id, "path" to file.absolutePath))
    Files.open(getApplication(), file, choose)
}
