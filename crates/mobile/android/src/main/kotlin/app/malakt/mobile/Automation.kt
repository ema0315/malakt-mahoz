package app.malakt.mobile

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.AlignmentLine
import androidx.compose.ui.layout.FirstBaseline
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset
import org.json.JSONObject

private val titles get() = mapOf("rule" to tr("スキル", "all"), "routine" to tr("ルーティン", "all"), "schedule" to tr("定時タスク", "all"), "catch" to tr("ルール", "all"))

fun Mobile.automation(kind: String, workspace: String) {
    val m = this
    val name = space(workspace)?.text("name").orEmpty()
    val title = titles.getValue(kind)
    layers.dialog(if (name.isEmpty()) title else tr("「{name}」の{title}", "name" to name, "title" to title), u(560)) {
        Box(Modifier.padding(bottom = s(1))) { Automation(m, kind, workspace, false) }
    }
}

fun Mobile.drop(kind: String, id: String) = act("drop", "kind" to kind, "id" to id)

@Composable
fun Beside(lead: Dp, gap: Dp, least: Dp, modifier: Modifier = Modifier, level: Boolean = false, label: @Composable () -> Unit, content: @Composable () -> Unit) =
    Layout({ Box { label() }; Box { content() } }, modifier.fillMaxWidth()) { items, limits ->
        val wide = limits.maxWidth
        val left = lead.roundToPx()
        val space = gap.roundToPx()
        if (wide - left - space >= least.roundToPx()) {
            val first = items[0].measure(Constraints(maxWidth = left))
            val second = items[1].measure(Constraints(maxWidth = wide - left - space))
            val name = first[FirstBaseline]
            val value = second[FirstBaseline]
            val apart = if (level && name != AlignmentLine.Unspecified && value != AlignmentLine.Unspecified) value - name else 0
            val down = maxOf(apart, 0)
            val under = maxOf(-apart, 0)
            layout(wide, maxOf(down + first.height, under + second.height)) {
                first.place(0, down)
                second.place(left + space, under)
            }
        } else {
            val first = items[0].measure(Constraints(maxWidth = wide))
            val second = items[1].measure(Constraints(maxWidth = wide))
            val below = first.height + s(1).roundToPx()
            layout(wide, below + second.height) {
                first.place(0, 0)
                second.place(0, below)
            }
        }
    }

@Composable
fun Lined(name: String, modifier: Modifier = Modifier, content: @Composable () -> Unit) =
    Beside(u(88), s(2), u(100), modifier, true, { Quiet(name, Modifier.padding(top = s(1)), Size.SM) }, content)

@Composable
fun Typed(
    value: String,
    modifier: Modifier = Modifier.fillMaxWidth(),
    hint: String = "",
    tip: String,
    tag: String,
    lines: Int = 1,
    small: Boolean = true,
    mono: Boolean = false,
    kind: KeyboardType = KeyboardType.Text,
    start: Boolean = false,
    all: Boolean = false,
    must: Boolean = false,
    put: (String) -> Unit,
) {
    var text by remember { mutableStateOf(value) }
    var loaded by remember { mutableStateOf(value) }
    var seen by remember { mutableStateOf(value) }
    val focus = remember { FocusRequester() }
    val blur = LocalFocusManager.current
    if (seen != value) {
        if (text == loaded) text = value
        loaded = value
        seen = value
    }
    LaunchedEffect(start) { if (start) focus.requestFocus() }
    val save = {
        if (text != loaded) {
            val next = if (lines > 1) text else text.trim()
            if (must && next.isEmpty()) {
                text = value
                loaded = value
            } else {
                loaded = text
                put(next)
            }
        }
    }
    if (lines > 1) {
        var field by remember { mutableStateOf(TextFieldValue(text)) }
        if (field.text != text) field = TextFieldValue(text)
        Field(field, { field = it; text = it.text }, modifier, hint, tip, tag, small = small, mono = mono, focus = focus, kind = kind, lines = lines, leave = save)
    } else Entry(
        text, { text = it }, modifier, hint, tip, tag, small = small, mono = mono, focus = focus, all = all, kind = kind,
        leave = save, done = { blur.clearFocus() },
    )
}

private fun Modifier.pull(start: Dp): Modifier = layout { item, limits ->
    val more = start.roundToPx()
    val placed = item.measure(limits.offset(horizontal = more))
    layout((placed.width - more).coerceAtLeast(0), placed.height) { placed.place(-more, 0) }
}

@Composable
fun Fold(open: Boolean) = Icon(if (open) "chevron-down" else "chevron-right", size = rem(.875f), tint = C.mutedText)

internal fun roomy(least: Dp) = if (Look.big) letters(Size.BASE) * 8 else least

@Composable
internal fun Shared(gap: Dp, least: Dp, modifier: Modifier, head: @Composable RowScope.() -> Unit, trail: @Composable RowScope.() -> Unit, space: Dp = s(1)) = Layout(
    {
        Row(horizontalArrangement = Arrangement.spacedBy(s(2)), verticalAlignment = Alignment.CenterVertically, content = head)
        Row(horizontalArrangement = Arrangement.spacedBy(space), verticalAlignment = Alignment.CenterVertically, content = trail)
    },
    modifier,
) { items, limits ->
    val wide = limits.maxWidth
    val side = items[1].measure(Constraints(maxWidth = wide))
    val part = if (side.width == 0) 0 else gap.roundToPx()
    val beside = side.width == 0 || wide - part - side.width >= least.roundToPx()
    val lead = items[0].measure(Constraints.fixedWidth(if (beside) wide - part - side.width else wide))
    if (beside) {
        val high = maxOf(lead.height, side.height, limits.minHeight)
        layout(wide, high) {
            lead.place(0, (high - lead.height) / 2)
            side.place(wide - side.width, (high - side.height) / 2)
        }
    } else layout(wide, lead.height + side.height) {
        lead.place(0, 0)
        side.place(wide - side.width, lead.height)
    }
}

@Composable
fun Unfold(open: Boolean, inside: @Composable () -> Unit) {
    val time = Look.span(200)
    val motion = tween<IntSize>(time, easing = Quint)
    AnimatedVisibility(open, Modifier.fillMaxWidth(), enter = expandVertically(motion) + fadeIn(tween(time)), exit = shrinkVertically(motion) + fadeOut(tween(time))) { inside() }
}

class Rolled<T>(val id: String, row: T, shown: Boolean) {
    var row by mutableStateOf(row)
    val state = MutableTransitionState(shown)
}

fun <T> roll(held: List<Rolled<T>>, rows: List<Pair<String, T>>, first: Boolean): List<Rolled<T>> {
    val known = held.associateBy { it.id }
    val next = rows.map { (id, row) -> (known[id] ?: Rolled(id, row, first)).also { it.row = row; it.state.targetState = true } }.toMutableList()
    val ids = rows.map { it.first }.toSet()
    held.forEachIndexed { index, old ->
        if (old.id in ids || (old.state.isIdle && !old.state.currentState)) return@forEachIndexed
        old.state.targetState = false
        val before = if (index == 0) -1 else next.indexOfFirst { it.id == held[index - 1].id }
        next.add(before + 1, old)
    }
    return next
}

@Composable
fun <T> Rolling(rows: List<Pair<String, T>>, most: Int = Int.MAX_VALUE, inside: @Composable (T) -> Unit) {
    val held = remember { arrayOf<List<Rolled<T>>?>(null) }
    val shown = roll(held[0].orEmpty(), rows, held[0] == null)
    held[0] = shown
    val time = Look.span(200)
    val motion = tween<IntSize>(time, easing = Quint)
    shown.forEachIndexed { index, item ->
        if (index < most) key(item.id) {
            AnimatedVisibility(
                item.state, Modifier.fillMaxWidth(), enter = expandVertically(motion) + fadeIn(tween(time)), exit = shrinkVertically(motion) + fadeOut(tween(time)),
            ) { inside(item.row) }
        }
    }
}

@Composable
fun Folding(
    tag: String,
    first: Boolean,
    open: Boolean,
    turn: () -> Unit,
    head: @Composable RowScope.() -> Unit,
    trail: @Composable RowScope.() -> Unit,
    top: Dp = s(1),
    inside: @Composable () -> Unit,
) {
    val blur = LocalFocusManager.current
    Column(
        Modifier.fillMaxWidth().background(if (open) C.accent.copy(alpha = C.accent.alpha * .4f) else Color.Transparent)
            .then(if (first) Modifier else Modifier.topLine()),
    ) {
        Shared(
            s(1), roomy(u(60)),
            Modifier.fillMaxWidth().folds(open).press(tag, active = C.muted) {
                blur.clearFocus()
                turn()
            }.heightIn(min = u(36)).padding(horizontal = s(3), vertical = s(.5f)),
            {
                Fold(open)
                head()
            },
            trail,
        )
        Unfold(open) { Box(Modifier.fillMaxWidth().padding(start = s(3), top = top, end = s(3), bottom = s(3))) { inside() } }
    }
}

@Composable
fun Automation(m: Mobile, kind: String, workspace: String, picker: Boolean) {
    var scope by rememberSaveable { mutableStateOf(workspace) }
    var open by rememberSaveable { mutableStateOf("") }
    var fresh by remember { mutableStateOf("") }
    val blur = LocalFocusManager.current
    val place = scope.ifEmpty { null }
    val shown = view(m, screen("auto", "kind" to kind, "workspace" to place)) ?: return
    val chosen = shown.obj("scope")
    val rows = shown.rows("rows")
    val lost = shown.rows("lost")
    val files = rememberLauncherForActivityResult(OpenMultipleDocuments()) { if (it.isNotEmpty()) m.importRules(it, place) }
    Stack(Modifier.fillMaxWidth()) {
        Shared(s(1), roomy(u(120)), Modifier.fillMaxWidth(), {
            Box(Modifier.weight(1f)) {
                if (picker && chosen.length() > 0) Central(chosen.text("name"), Modifier.widthIn(max = CONTROL).fillMaxWidth(), "$kind-scope", tr("ワークスペース")) { at ->
                    m.setMenu(at, chosen.rows("menu")) {
                        blur.clearFocus()
                        open = ""
                        scope = it.text("scope")
                    }
                }
            }
        }, {
            if (shown.text("import").isNotEmpty()) Btn(label = shown.text("import"), icon = "upload", fill = Fill.Ghost, size = Big.S, tag = "$kind-import", wraps = true) {
                blur.clearFocus()
                files.launch(arrayOf("*/*"))
            }
            Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = shown.text("add"), tag = "$kind-add") {
                blur.clearFocus()
                m.act("make", "kind" to kind, "workspace" to place) {
                    open = it.text("id")
                    fresh = open
                }
            }
        })
        if (rows.isNotEmpty() || lost.isNotEmpty()) Column(Modifier.fillMaxWidth().panel(Color.Transparent, C.border, Round.md)) {
            rows.forEachIndexed { index, row ->
                val id = row.text("id")
                key(id) { AutoRow(m, kind, row, scope, index == 0, open == id, fresh == id) { open = if (open == id) "" else id } }
            }
            lost.forEachIndexed { index, row -> Lost(m, row, rows.isEmpty() && index == 0) }
        }
    }
}

@Composable
private fun Lost(m: Mobile, row: JSONObject, first: Boolean) = Row(
    Modifier.fillMaxWidth().then(if (first) Modifier else Modifier.topLine()).heightIn(min = u(36)).padding(horizontal = s(3)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    Icon("trash", size = rem(.875f), tint = C.mutedText)
    Quiet(row.text("name"), Modifier.weight(1f), Size.SM, lines = 1)
    Btn(icon = "rotate-ccw", fill = Fill.Ghost, size = Big.XS, tip = tr("戻す"), tag = "restore:${row.text("name")}") { m.act(row.obj("act")) }
}

@Composable
private fun AutoRow(m: Mobile, kind: String, row: JSONObject, workspace: String, first: Boolean, open: Boolean, fresh: Boolean, turn: () -> Unit) {
    val id = row.text("id")
    val on = row.optBoolean("enabled")
    val fixed = row.optBoolean("fixed")
    val blur = LocalFocusManager.current
    Folding("$kind:$id", first, open, turn, {
        if (open && !fixed) Typed(row.text("name"), Modifier.weight(1f).pull(u(8)).padding(end = s(1)), tip = row.text("tip"), tag = "$kind-name", small = false, start = fresh, all = true, must = true) {
            m.act("put", "kind" to kind, "id" to id, "key" to "name", "value" to it)
        }
        else Wrap(Modifier.weight(1f), gapY = 0.dp) {
            if (fixed) Icon("folder", size = rem(.875f), tint = C.mutedText)
            Txt(row.text("name"), color = if (on) ink() else C.mutedText)
            if (row.text("note").isNotEmpty()) Quiet(row.text("note"), lines = 1)
        }
    }, {
        val state = row.obj("state")
        Btn(
            state.text("text"), fill = Fill.Ghost, size = Big.XS, tip = state.text("tip"), tag = "$kind-state:$id", tint = if (on) null else C.mutedText,
            more = true, place = { m.setMenu(it, state.rows("menu")) {} },
        ) {}
        if (row.optBoolean("run")) {
            if (m.talks.values.any { it.running && it.routine == id }) Shimmer(tr("実行中"))
            else Btn(icon = "play", fill = Fill.Ghost, size = Big.XS, tip = tr("今すぐ実行"), tag = "routine-run:$id") {
                blur.clearFocus()
                m.runRoutine(row.text("bot"), id, workspace)
            }
        }
        if (open && !fixed) Btn(icon = "trash", fill = Fill.Ghost, size = Big.XS, tip = tr("削除"), tag = "$kind-delete:$id") { m.drop(kind, id) }
        else Spacer(Modifier.size(TOUCH))
    }, if (kind == "rule") 0.dp else s(1)) {
        Stack(Modifier.fillMaxWidth()) {
            for (field in row.rows("fields")) key(field.text("id")) { AutoField(m, field, "$kind-${field.text("id")}", kind == "rule") }
        }
    }
}

@Composable
fun AutoField(m: Mobile, row: JSONObject, tag: String, tall: Boolean = false) {
    if (row.text("name").isEmpty()) AutoControl(m, row, tag, tall) else Lined(row.text("name")) { AutoControl(m, row, tag, tall) }
}

@Composable
private fun AutoControl(m: Mobile, row: JSONObject, tag: String, tall: Boolean) {
    val drop = { value: Any -> m.put(row.with("field" to "${row.text("id")}.remove"), value) }
    when (row.text("look")) {
        "menu" -> Stack(gap = s(1)) {
            Wrap(gap = s(2), gapY = s(1)) {
                MenuFace(row, tag) { m.setMenu(it, row.rows("menu")) {} }
                if (row.text("note").isNotEmpty()) Quiet(row.text("note"), size = Size.SM)
            }
            for (role in row.rows("roles")) Line {
                Txt(role.text("name"), Modifier.weight(1f, false), lines = 1)
                Btn(
                    role.text("text"), "users", fill = Fill.Ghost, size = Big.XS, tip = tr("{name} の役", "name" to role.text("name")), tag = "$tag-role:${role.text("name")}",
                    more = true, place = { m.setMenu(it, role.rows("menu")) {} },
                ) {}
            }
        }
        "words" -> if (row.optBoolean("quiet")) Quiet(row.text("value")) else Txt(row.text("value"))
        "text" -> Typed(row.text("value"), hint = row.text("hint"), tip = row.text("name"), tag = tag) { m.put(row, it) }
        "area" -> if (tall) Typed(row.text("value"), Modifier.fillMaxWidth().height(u(120)), row.text("hint"), row.text("name"), tag, 2, false) { m.put(row, it) }
        else Typed(row.text("value"), hint = row.text("hint"), tip = row.text("name"), tag = tag, lines = 3) { m.put(row, it) }
        "urls" -> Wrap(gap = s(1.5f)) {
            for (url in row.rows("rows")) Row(
                Modifier.widthIn(max = u(260)).panel(C.background, C.border, Round.md).padding(start = s(2), end = s(.5f)).padding(vertical = s(.5f)),
                Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
            ) {
                Icon(url.text("icon"), size = rem(.875f))
                Txt(url.text("text"), Modifier.weight(1f, false), lines = 1)
                RemoveX(tr("URL を外す"), "$tag-remove:${url.text("id")}") { drop(url.text("id")) }
            }
            Adding(m, row, tag, Modifier.width(u(220)))
        }
        "tags" -> Wrap(gap = s(1.5f)) {
            if (row.text("note").isNotEmpty()) Quiet(row.text("note"), size = Size.SM)
            for (label in row.rows("rows")) Row(
                Modifier.clip(CircleShape).background(C.secondary).padding(start = s(2.5f), end = s(.5f)).padding(vertical = s(.5f)),
                Arrangement.spacedBy(s(.5f)), Alignment.CenterVertically,
            ) {
                Txt(label.text("text"), color = C.secondaryText, lines = 1)
                RemoveX(tr("ラベル「{name}」を外す", "name" to label.text("text")), "$tag-remove:${label.text("id")}") { drop(label.text("id")) }
            }
            row.optJSONObject("reset")?.let { Btn(it.text("name"), fill = Fill.Ghost, size = Big.XS, tag = "$tag-reset") { m.act(it.obj("act")) } }
            Adding(m, row, tag, Modifier.width(u(168)))
        }
        "files" -> Kept(m, row, tag)
        else -> Stack(Modifier.fillMaxWidth(), s(1)) {
            row.rows("rows").forEachIndexed { index, task ->
                Line(Modifier.fillMaxWidth()) {
                    Icon("circle", size = rem(.875f), tint = C.mutedText)
                    Txt(task.text("text"), Modifier.weight(1f), lines = 1)
                    RemoveX(tr("サブタスク「{name}」を外す", "name" to task.text("text")), "$tag-remove:$index") { drop(index) }
                }
            }
            Adding(m, row, tag, Modifier.fillMaxWidth())
        }
    }
}

@Composable
fun MenuFace(row: JSONObject, tag: String, place: (Rect) -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val shape = RoundedCornerShape(Round.md)
    Row(
        Modifier.keep { bounds = it }.heightIn(min = rem(1.5f))
            .press(tag, "${row.text("name")}: ${row.text("text")}", base = C.background, active = C.pressed, corner = Round.md) { place(bounds) }
            .edge(1.dp, C.input, shape).padding(horizontal = s(2)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        val face = row.optJSONObject("face")
        if (face != null) Face(face, rem(1)) else Icon(row.text("icon"), size = rem(.875f), tint = C.mutedText)
        Txt(row.text("text"), Modifier.weight(1f, false), lines = 1, leading = 1.25f)
        Icon("chevron-down", size = rem(.875f), tint = C.mutedText)
    }
}

@Composable
private fun Adding(m: Mobile, row: JSONObject, tag: String, modifier: Modifier) {
    var text by remember { mutableStateOf("") }
    val add = {
        val next = text.trim()
        if (next.isNotEmpty()) {
            text = ""
            m.put(row, next)
        }
    }
    val kind = if (row.text("look") == "urls") KeyboardType.Uri else KeyboardType.Text
    Entry(text, { text = it }, modifier, row.text("hint"), tag = tag, small = true, kind = kind, leave = add, done = add)
}

@Composable
private fun Kept(m: Mobile, row: JSONObject, tag: String) {
    val schedule = row.text("schedule")
    val pick = rememberLauncherForActivityResult(OpenMultipleDocuments()) { if (it.isNotEmpty()) m.attach(it, schedule, true) }
    Stack(Modifier.fillMaxWidth(), s(1)) {
        for (file in row.rows("rows")) Line(Modifier.fillMaxWidth()) {
            Txt(file.text("text"), Modifier.weight(1f), lines = 1)
            Quiet(file.text("size"), lines = 1)
            Btn(tr("外す"), fill = Fill.Ghost, size = Big.XS, tip = tr("「{name}」を外す", "name" to file.text("text")), tag = "$tag-remove:${file.text("id")}") {
                m.detach(file.text("id"), schedule, true)
            }
        }
        Btn(tr("ファイルを添付"), "paperclip", fill = Fill.Ghost, size = Big.XS, tag = "$tag-add") { pick.launch(arrayOf("*/*")) }
    }
}
