package app.malakt.mobile

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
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

private val asking = Regex("(^|[\\s（(、。])[@＠]([^\\s@＠]*)$")

fun TextFieldValue.asked(): String? = asking.find(text.take(selection.min))?.groupValues?.get(2)

fun TextFieldValue.mention(name: String): TextFieldValue {
    val head = text.take(selection.min)
    val from = head.length - asked().orEmpty().length - 1
    val put = "@$name "
    return TextFieldValue(head.take(from) + put + text.drop(selection.max), TextRange(from + put.length))
}

@Composable
fun Mentions(field: TextFieldValue, people: List<JSONObject>, pick: (TextFieldValue) -> Unit) {
    val asked = field.asked() ?: return
    val found = people.filter { it.text("name").contains(asked, true) }
    if (found.isEmpty()) return
    Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(s(1))) {
        for (person in found) Row(
            Modifier.press("mention:${person.text("name")}", base = C.popover, active = C.accent, corner = Round.md) { pick(field.mention(person.text("name"))) }
                .border(1.dp, C.border, RoundedCornerShape(Round.md)).heightIn(min = 34.dp).padding(horizontal = s(2)),
            Arrangement.spacedBy(s(1.5f)), Alignment.CenterVertically,
        ) {
            Speaker(person, u(18))
            Txt(person.text("name"), lines = 1)
        }
    }
}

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
    var field by remember(key) { mutableStateOf(TextFieldValue(m.drafts[key].ifEmpty { start }).let { it.copy(selection = TextRange(it.text.length)) }) }
    val kept = m.drafts[key]
    if (kept != field.text && !(kept.isEmpty() && field.text == start)) field = TextFieldValue(kept, TextRange(kept.length))
    val put = { next: TextFieldValue ->
        field = next
        m.drafts[key] = next.text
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
            Row(verticalAlignment = Alignment.Bottom) {
                Sheeted("書く", !preview) { preview = false }
                Sheeted("プレビュー", preview) { preview = true }
            }
            if (preview) {
                val shown = view(m, screen("prose", "text" to field.text))
                Box(Modifier.fillMaxWidth().heightIn(min = rem(6)).border(1.dp, C.input, RoundedCornerShape(Round.md)).padding(s(3))) {
                    if (field.text.isBlank()) Quiet("本文がありません", size = Size.SM) else Prose(m, shown?.rows("blocks").orEmpty())
                }
            } else Field(field, put, Modifier.fillMaxWidth(), hint, tag = "composer", focus = focus, lines = lines)
        }
        if (!preview) Mentions(field, mentions, put)
        Wrap(gap = s(2)) {
            first()
            if (task.isNotEmpty()) Btn("ファイルを添付", "paperclip", size = Big.XS) { files.launch(arrayOf("*/*")) }
        }
    }
}

@Composable
private fun Sheeted(name: String, on: Boolean, run: () -> Unit) {
    val mark = C.primary
    val shape = RoundedCornerShape(topStart = Round.md, topEnd = Round.md)
    Box(
        Modifier.press(name, base = if (on) C.accent else Color.Transparent, active = C.pressed, corner = Round.md, run = run)
            .then(if (on) Modifier.border(1.dp, C.border, shape) else Modifier)
            .drawBehind {
                if (on) drawRoundRect(mark, Offset(u(6).toPx(), size.height - u(2.5f).toPx()), androidx.compose.ui.geometry.Size(size.width - u(12).toPx(), u(2.5f).toPx()), CornerRadius(u(2).toPx()))
            }.heightIn(min = 34.dp).padding(horizontal = s(3), vertical = s(1)),
        contentAlignment = Alignment.Center,
    ) { Txt(name, color = if (on) C.accentText else ink(), bold = true, lines = 1) }
}

@Composable
fun Dot(on: Boolean, tip: String, tag: String, run: () -> Unit) = Box(
    Modifier.size(s(5)).press(tag, tip, base = if (on) C.success else C.background, active = C.success.copy(alpha = .3f), corner = 99.dp, run = run)
        .border(1.dp, if (on) C.success else C.mutedText.copy(alpha = .6f), CircleShape).clip(CircleShape),
    contentAlignment = Alignment.Center,
) { if (on) Icon("check", size = s(3.5f), tint = C.successText) }
