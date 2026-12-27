package app.malakt.mobile

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import org.json.JSONObject

fun TextFieldValue.insert(text: String): TextFieldValue {
    val at = selection.min
    return TextFieldValue(this.text.replaceRange(at, selection.max, text), TextRange(at + text.length))
}

fun TextFieldValue.line(line: String): TextFieldValue {
    val before = text.take(selection.min)
    val after = text.drop(selection.max)
    val lead = if (before.isEmpty() || before.endsWith('\n')) "" else "\n"
    val trail = if (after.startsWith('\n')) "" else "\n"
    return insert(lead + line + trail)
}

private fun suggested(before: String, faces: List<JSONObject>): List<JSONObject> {
    if (faces.isEmpty() || before.none { it in "@＠" }) return emptyList()
    val names = faces.map { json("name" to it.text("name"), "bot" to it.optBoolean("bot")) }
    return JSONObject(Main.call("", json("suggest" to "mentions", "before" to before, "faces" to names).toString())).rows("found")
}

@Composable
fun Mentions(field: TextFieldValue, people: List<JSONObject>, pick: (TextFieldValue) -> Unit) {
    val before = field.text.take(field.selection.min)
    val found = remember(before, people) { suggested(before, people) }
    if (found.isEmpty()) return
    Wrap(gap = s(1)) {
        for (hit in found) {
            val person = people[hit.getInt("at")]
            val head = hit.text("before")
            Row(
                Modifier.press("mention:${person.text("name")}", active = C.pressed, corner = Round.md) { pick(TextFieldValue(head + field.text.drop(field.selection.max), TextRange(head.length))) }
                    .edge(1.dp, C.border, RoundedCornerShape(Round.md)).padding(start = s(1), end = s(2)).padding(vertical = s(.5f)),
                Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
            ) {
                Speaker(person.with("main" to false), u(18))
                Txt("@" + person.text("name"), lines = 1)
                if (person.optBoolean("main")) MainStar()
            }
        }
    }
}

@Composable
fun Calls(field: TextFieldValue, skills: List<JSONObject>, pick: (TextFieldValue) -> Unit) {
    val before = field.text.take(field.selection.min)
    val found = remember(before, skills) {
        if (skills.isEmpty() || before.none { it in "/／" }) emptyList()
        else JSONObject(Main.call("", json("suggest" to "calls", "before" to before, "names" to skills.map { it.text("name") }).toString())).rows("found")
    }
    if (found.isEmpty()) return
    val scroll = rememberScrollState()
    Column(Modifier.fillMaxWidth().heightIn(max = u(192)).fadingBar(scroll).verticalScroll(scroll).testTag("calls")) {
        for (hit in found) {
            val skill = skills[hit.getInt("at")]
            val head = hit.text("before")
            Row(
                Modifier.fillMaxWidth().press("call:${skill.text("name")}", active = C.pressed, corner = Round.md) { pick(TextFieldValue(head + field.text.drop(field.selection.max), TextRange(head.length))) }
                    .heightIn(min = TOUCH).padding(horizontal = s(2)),
                Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
            ) {
                Txt("/" + skill.text("name"), Modifier.widthIn(max = u(200)), lines = 1)
                Quiet(skill.text("about"), Modifier.weight(1f), lines = 1)
            }
        }
    }
}

private val strong @Composable get() = lerp(C.border, C.foreground, .35f)

@Composable
fun Composer(
    m: Mobile,
    key: String,
    mentions: List<JSONObject>,
    task: String,
    hint: String = "",
    focus: FocusRequester? = null,
    start: String = "",
    lines: Int = 4,
    first: @Composable () -> Unit = {},
) {
    var preview by remember(key) { mutableStateOf(false) }
    var lit by remember(key) { mutableStateOf(false) }
    var seen by remember(key) { mutableIntStateOf(0) }
    val edge = if (lit) C.ring else strong
    var field by remember(key) { mutableStateOf(TextFieldValue(m.drafts.peek(key).ifEmpty { start }).let { it.copy(selection = TextRange(it.text.length)) }) }
    val kept = m.drafts[key]
    if (kept != field.text && !(kept.isEmpty() && field.text == start)) field = TextFieldValue(kept, TextRange(kept.length))
    val put = { next: TextFieldValue ->
        val written = next.text != field.text
        field = next
        if (written) m.drafts[key] = next.text
    }
    val files = rememberLauncherForActivityResult(OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) m.run {
            for (uri in uris) m.staged(uri) { file ->
                val added = m.send(native("attach", "id" to task, "path" to file.absolutePath, "schedule" to false))
                put(field.line(added.text("text")))
            }
            m.load()
        }
    }
    Stack(Modifier.fillMaxWidth()) {
        Column {
            Row(Modifier.zIndex(1f), Arrangement.spacedBy(s(1)), Alignment.Bottom) {
                Sheeted(tr("書く"), !preview, edge) { preview = false }
                Sheeted(tr("プレビュー"), preview, strong) { preview = true }
            }
            if (preview) {
                val shown = view(m, screen("prose", "text" to field.text))
                val high = with(LocalDensity.current) { if (seen > 0) seen.toDp() else u(88) }
                val shape = RoundedCornerShape(Round.md)
                Box(Modifier.fillMaxWidth().heightIn(min = high).clip(shape).background(C.background).edge(1.dp, strong, shape).padding(horizontal = s(3), vertical = s(2))) {
                    if (field.text.isBlank()) Quiet(tr("プレビューするものがありません"), size = Size.SM) else Prose(m, shown?.rows("blocks").orEmpty())
                }
            } else {
                val shape = RoundedCornerShape(topStart = 0.dp, topEnd = Round.md, bottomEnd = Round.md, bottomStart = Round.md)
                Box(Modifier.fillMaxWidth().onSizeChanged { seen = it.height }.onFocusChanged { lit = it.hasFocus }.clip(shape).background(C.field).edge(1.dp, edge, shape).padding(horizontal = 10.dp, vertical = 8.dp)) {
                    Field(field, put, Modifier.fillMaxWidth(), hint, tag = "composer", focus = focus, lines = lines, most = Int.MAX_VALUE, bare = true)
                }
            }
        }
        if (!preview) Mentions(field, mentions, put)
        Wrap(gap = s(2)) {
            first()
            if (task.isNotEmpty()) Btn(tr("ファイルを添付"), "paperclip", size = Big.XS) { files.launch(arrayOf("*/*")) }
        }
    }
}

fun Modifier.sheetEdge(line: Color, corner: Dp) = drawWithContent {
    drawContent()
    val wide = 1.dp.toPx()
    val round = corner.toPx()
    val path = Path().apply {
        moveTo(wide / 2, size.height)
        lineTo(wide / 2, round)
        arcTo(androidx.compose.ui.geometry.Rect(wide / 2, wide / 2, 2 * round - wide / 2, 2 * round - wide / 2), 180f, 90f, false)
        lineTo(size.width - round, wide / 2)
        arcTo(androidx.compose.ui.geometry.Rect(size.width - 2 * round + wide / 2, wide / 2, size.width - wide / 2, 2 * round - wide / 2), 270f, 90f, false)
        lineTo(size.width - wide / 2, size.height)
    }
    drawPath(path, line, style = Stroke(wide))
}

fun Modifier.sheetMark(color: Color) = drawBehind {
    val side = 1.dp.toPx() + u(6).toPx()
    val high = u(2.5f).toPx()
    drawRoundRect(color, Offset(side, size.height - high), androidx.compose.ui.geometry.Size(size.width - 2 * side, high), CornerRadius(high / 2))
}

@Composable
private fun Sheeted(name: String, on: Boolean, line: Color, run: () -> Unit) {
    val shape = RoundedCornerShape(topStart = Round.md, topEnd = Round.md)
    Box(
        Modifier.then(if (on) Modifier.layout { item, limits ->
            val placed = item.measure(limits)
            layout(placed.width, placed.height - 1.dp.roundToPx()) { placed.place(0, 0) }
        } else Modifier)
            .then(if (on) Modifier.sheetEdge(line, Round.md) else Modifier)
            .clip(shape).press(name, base = if (on) C.accent else Color.Transparent, active = C.pressed, run = run)
            .then(if (on) Modifier.sheetMark(C.primary) else Modifier).padding(top = 1.dp).padding(horizontal = s(3) + 1.dp, vertical = s(1)),
        contentAlignment = Alignment.Center,
    ) { Txt(name, color = if (on) C.foreground else C.mutedText, bold = true, lines = 1) }
}

@Composable
fun Dot(on: Boolean, tip: String, tag: String, run: () -> Unit) = Box(
    Modifier.size(s(5)).press(tag, tip, base = if (on) C.success else C.background, active = C.success.copy(alpha = .3f), corner = 99.dp, run = run)
        .border(1.dp, if (on) C.success else C.mutedText.copy(alpha = .6f), CircleShape).clip(CircleShape),
    contentAlignment = Alignment.Center,
) { if (on) Icon("check", size = s(3.5f), tint = C.successText) }
