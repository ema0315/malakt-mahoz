package app.malakt.mobile

import androidx.compose.foundation.layout.size
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.unit.IntOffset
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.flow.first
import org.json.JSONObject

fun Mobile.setMenu(at: Rect, rows: List<JSONObject>, set: (JSONObject) -> Unit) = layers.menu(at, choices(rows, set))

fun Mobile.pickDate(at: Rect, id: String, field: String, value: String) = layers.popup(at, edge = u(8)) { layer ->
    var now by remember { mutableStateOf(value) }
    Popover(Modifier.widthIn(max = u(340)).fillMaxWidth(), s(2)) {
        DatePicker(this@pickDate, now, json("task" to id, "field" to field)) { next ->
            now = next
            act("date", "id" to id, "field" to field, "value" to next)
            if (next.isEmpty()) layers.close(layer)
        }
    }
}

fun Mobile.pickDate(at: Rect, value: String, about: JSONObject, change: (String) -> Unit) = layers.popup(at, edge = u(8)) { layer ->
    var now by remember { mutableStateOf(value) }
    Popover(Modifier.widthIn(max = u(340)).fillMaxWidth(), s(2)) {
        DatePicker(this@pickDate, now, about) { next ->
            now = next
            change(next)
            if (next.isEmpty()) layers.close(layer)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun DatePicker(m: Mobile, value: String, about: JSONObject, clear: Boolean = true, change: (String) -> Unit) {
    var date by remember(value) { mutableStateOf<String?>(null) }
    var time by remember(value) { mutableStateOf<String?>(null) }
    var month by remember { mutableStateOf<String?>(null) }
    val shown = value.take(10).replace('-', '/')
    val clock = value.drop(11)
    val ask = screen("days", "value" to value, "date" to (date ?: shown), "time" to (time ?: clock), "month" to month).merged(about)
    val days = view(m, ask) ?: return
    val apply = {
        val typed = if (date.isNullOrBlank()) "" else days.text("typed")
        val timed = if (time.isNullOrBlank()) "" else days.text("typedTime")
        if (typed.isNotEmpty()) change(typed) else if (timed.isNotEmpty()) change(timed)
    }
    Stack(Modifier.fillMaxWidth(), s(3)) {
        Row(horizontalArrangement = Arrangement.spacedBy(s(2))) {
            Stack(Modifier.weight(1f), s(1)) {
                FieldLabel(tr("日付"))
                Entry(date ?: shown, { date = it }, Modifier.fillMaxWidth(), tip = tr("日付"), tag = "date", small = true, done = apply)
                Hint(days.obj("dateHint"))
            }
            Stack(Modifier.width(u(128)), s(1)) {
                FieldLabel(tr("時刻（任意）"))
                Entry(time ?: clock, { time = it }, Modifier.fillMaxWidth(), tip = tr("時刻"), tag = "time", small = true, enabled = value.isNotEmpty(), done = apply)
                Hint(days.obj("timeHint"))
            }
        }
        Wrap(gap = s(1.5f)) { for (day in days.rows("quick")) Pill(day.text("name"), day.optBoolean("on")) { month = null; change(day.text("value")) } }
        Column {
            FlowRow(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, itemVerticalAlignment = Alignment.CenterVertically) {
                var bounds by remember { mutableStateOf(Rect.Zero) }
                Row(
                    Modifier.keep { bounds = it }.press("month", corner = Round.md) {
                        m.layers.menu(bounds, days.rows("months").map { Choice(it.text("name"), checked = it.optBoolean("on")) { month = it.text("value") } })
                    }.heightIn(min = s(8)).padding(start = s(2), end = s(1.5f)),
                    Arrangement.spacedBy(s(.5f)), Alignment.CenterVertically,
                ) {
                    Txt(days.text("title"), bold = true, lines = 1)
                    Icon("chevron-down", size = rem(.875f), tint = C.mutedText)
                }
                Line(gap = s(1)) {
                    Plain(tr("今日")) { month = days.text("now") }
                    Turn("chevron-left", tr("前の月")) { month = days.text("before") }
                    Turn("chevron-right", tr("次の月")) { month = days.text("after") }
                }
            }
            Row(Modifier.fillMaxWidth().padding(top = s(1))) {
                days.strings("weekdays").forEachIndexed { index, name ->
                    Txt(
                        name, Modifier.weight(1f).padding(vertical = s(1)), Size.XS,
                        if (index == 0) sunday else if (index == 6) saturday else C.mutedText, true, align = TextAlign.Center,
                    )
                }
            }
            for (week in days.rows("days").chunked(7)) Row(Modifier.fillMaxWidth()) {
                week.forEachIndexed { at, day ->
                    val inside = day.optBoolean("band")
                    val first = !inside || at == 0 || !week[at - 1].optBoolean("band")
                    val last = !inside || at == 6 || !week[at + 1].optBoolean("band")
                    DayCell(day, first, last, Modifier.weight(1f)) { change(day.text("value")) }
                }
            }
            val holidays = days.rows("holidays")
            Box(Modifier.padding(top = s(1.5f))) {
                if (holidays.isEmpty()) Quiet(days.text("noHoliday"))
                else Wrap(gap = s(3), gapY = s(.5f)) {
                    for (day in holidays) Line(gap = s(1)) {
                        Txt(day.text("day"), size = Size.XS, color = sunday, bold = true)
                        Txt(day.text("name"), size = Size.XS)
                    }
                }
            }
            val legend = days.rows("legend")
            if (legend.isNotEmpty()) Wrap(Modifier.padding(top = s(1)), s(3), 0.dp) {
                for (mark in legend) Line(gap = s(1)) {
                    if (mark.text("kind") == "base") Box(Modifier.size(s(3), s(.5f)).clip(CircleShape).background(C.primary))
                    else Box(Modifier.size(s(3), u(10)).clip(RoundedCornerShape(s(.5f))).background(C.accent))
                    Quiet(mark.text("name"))
                }
            }
        }
        Wrap(Modifier.fillMaxWidth().topLine().padding(top = s(2.5f)), s(1.5f)) {
            FieldLabel(tr("時刻"), Modifier.padding(end = s(.5f)))
            for (at in days.rows("times")) Pill(at.text("name"), at.optBoolean("on"), !at.isNull("value")) { change(at.text("value")) }
        }
    }
    if (clear) ClearRow(Modifier.padding(top = s(2))) { change("") }
}

@Composable
private fun ClearRow(modifier: Modifier = Modifier, run: () -> Unit) =
    Row(modifier.fillMaxWidth().topLine().padding(top = s(2))) { Plain(tr("クリア")) { run() } }

@Composable
private fun Turn(icon: String, tip: String, run: () -> Unit) = Box(
    Modifier.size(TOUCH).press(tip, tip, base = C.background, active = C.pressed, corner = Round.md, run = run).edge(1.dp, C.input, RoundedCornerShape(Round.md)),
    contentAlignment = Alignment.Center,
) { Icon(icon, size = grip(rem(.875f))) }

private val sunday get() = Color(if (Look.dark) 0xfff58f9c else 0xffbe3348)

private val saturday get() = Color(if (Look.dark) 0xff8cc6f0 else 0xff2b67a3)

@Composable
private fun Hint(hint: JSONObject) =
    Txt(hint.text("text"), Modifier.heightIn(min = s(4)), Size.XS, C.tone(hint.text("tone")), bold = hint.text("tone") == "danger")

@Composable
private fun DayCell(day: JSONObject, first: Boolean, last: Boolean, modifier: Modifier, run: () -> Unit) {
    val on = day.optBoolean("on")
    val other = day.optBoolean("other")
    val band = if (other) C.accent else if (day.optBoolean("band")) C.accent.copy(alpha = C.accent.alpha * .5f) else Color.Transparent
    val left = if (first) Round.md else 0.dp
    val right = if (last) Round.md else 0.dp
    val mark = if (on) C.primaryText else sunday
    val ink = when (day.text("tone")) { "danger" -> sunday; "info" -> saturday; else -> C.foreground }
    Box(modifier.clip(RoundedCornerShape(left, right, right, left)).background(band).padding(1.dp)) {
        Box(
            Modifier.fillMaxWidth().heightIn(min = s(8)).alpha(if (day.optBoolean("out") && !on) .45f else 1f)
                .press("day:${day.text("value").take(10)}", day.text("value").take(10), base = if (on) C.primary else Color.Transparent, active = C.pressed, corner = Round.md, run = run)
                .then(
                    if (day.optBoolean("today")) Modifier.border(2.dp, if (on) C.primaryText.copy(alpha = .8f) else C.foreground.copy(alpha = .6f), RoundedCornerShape(Round.md))
                    else Modifier,
                ),
            contentAlignment = Alignment.Center,
        ) {
            Txt(day.text("day"), color = if (on) C.primaryText else ink, bold = on || other, lines = 1)
            if (day.text("holiday").isNotEmpty()) Box(Modifier.align(Alignment.TopEnd).padding(top = s(1), end = u(6)).size(s(1.5f)).clip(CircleShape).background(mark))
            if (day.optBoolean("base")) Box(
                Modifier.align(Alignment.BottomCenter).padding(start = s(2), end = s(2), bottom = s(1)).fillMaxWidth().height(s(.5f))
                    .clip(CircleShape).background(if (on) C.primaryText else C.primary),
            )
        }
    }
}

fun Mobile.pickEstimate(at: Rect, id: String, value: String) = layers.popup(at, edge = u(8)) { layer ->
    var text by remember { mutableStateOf(value) }
    val look = view(this, screen("estimate", "text" to text))
    val save = { next: String ->
        text = next
        act("estimate", "id" to id, "text" to next)
        Unit
    }
    Popover(Modifier.widthIn(max = u(320)).fillMaxWidth(), s(2)) {
        Stack(gap = s(3)) {
            Stack(gap = s(1)) {
                Entry(
                    text, { text = it }, Modifier.fillMaxWidth(), tip = tr("予想工数"), tag = "estimate", small = true,
                    leave = { if (look?.optBoolean("readable") == true && text != value) save(text) },
                ) {
                    if (look?.optBoolean("readable") == true) {
                        save(text)
                        layers.close(layer)
                    }
                }
                Hint(look?.obj("hint") ?: JSONObject())
            }
            Wrap(gap = s(1.5f)) { for (time in look?.rows("common").orEmpty()) Pill(time.text("name"), time.optBoolean("on")) { save(time.text("name")) } }
            Row(Modifier.fillMaxWidth().topLine().padding(top = s(2.5f)), Arrangement.spacedBy(s(2))) {
                for (unit in look?.rows("units").orEmpty()) Column(Modifier.weight(1f), Arrangement.spacedBy(s(.5f)), Alignment.CenterHorizontally) {
                    val name = unit.text("name")
                    val count = unit.optInt("count")
                    FieldLabel(name)
                    Line(gap = s(.5f)) {
                        Btn(icon = "minus", fill = Fill.Ghost, size = Big.XS, tip = tr("{name}を減らす", "name" to name), enabled = count > 0) { save(unit.text("less")) }
                        Txt("$count", Modifier.widthIn(min = u(22)), color = if (count == 0) C.mutedText else ink(), align = TextAlign.Center)
                        Btn(icon = "plus", fill = Fill.Ghost, size = Big.XS, tip = tr("{name}を増やす", "name" to name)) { save(unit.text("more")) }
                    }
                }
            }
            ClearRow {
                save("")
                layers.close(layer)
            }
        }
    }
}

fun Mobile.spaceIcon(id: String) {
    val space = space(id) ?: return
    val names = JSONObject().apply { palette.forEach { (name, tint) -> put(tint, name) } }
    iconDialog(tr("「{name}」のアイコン", "name" to space.text("name")), space.text("icon"), names.text(space.text("tint"))) { icon, color ->
        act("workspace_icon", "id" to id, "icon" to icon, "color" to color.ifEmpty { null })
    }
}

val palette = listOf(
    "red" to "#e5484d", "orange" to "#f76b15", "yellow" to "#d99a00", "green" to "#30a46c",
    "teal" to "#12a594", "blue" to "#3e63dd", "purple" to "#8e4ec6", "pink" to "#d6409f",
)

fun Mobile.iconDialog(title: String, icon: String, color: String, change: (String, String) -> Unit) = layers.dialog(title, 540.dp, tall = true, bare = true) {
    IconPicker(this@iconDialog, icon, color, change)
}

@Composable
fun ColumnScope.IconPicker(m: Mobile, first: String, tinted: String, change: (String, String) -> Unit) {
    var icon by remember { mutableStateOf(first) }
    var color by remember { mutableStateOf(tinted) }
    var query by remember { mutableStateOf("") }
    var category by remember { mutableStateOf<Int?>(null) }
    var limit by remember { mutableIntStateOf(120) }
    val found = view(m, screen("glyphs", "q" to query, "category" to category, "limit" to limit)) ?: return
    val pick = { next: String, tint: String ->
        icon = next
        color = tint
        change(next, tint)
    }
    val image = rememberLauncherForActivityResult(OpenDocument()) { uri ->
        if (uri != null) m.run { m.staged(uri) { file -> pick(m.send(edit("add_icon", "path" to file.absolutePath)).text("name"), color) } }
    }
    Stack(Modifier.padding(horizontal = s(4)), s(3)) {
        Wrap(gap = s(1)) {
            Swatch(C.foreground, color.isEmpty(), tr("標準")) { pick(icon, "") }
            for (choice in found.rows("colors")) Swatch(hex(choice.text("tint")), color == choice.text("name"), choice.text("name")) { pick(icon, choice.text("name")) }
        }
        Entry(query, { query = it; limit = 120 }, Modifier.fillMaxWidth(), tip = tr("アイコンを検索"), tag = "icon-search", icon = "search", clear = true)
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1)), Alignment.CenterVertically) {
            for (choice in found.rows("categories")) {
                val at = choice.optInt("value")
                Btn(icon = choice.text("icon"), fill = Fill.Ghost, size = Big.L, tip = choice.text("name"), on = category == at) { category = if (category == at) null else at }
            }
            Push()
            Btn(icon = "image-plus", fill = Fill.Ghost, size = Big.L, tip = tr("画像を追加")) { image.launch(arrayOf("image/*")) }
        }
    }
    val names = found.strings("own") + found.strings("icons")
    val scroll = rememberLazyGridState()
    val choose: (String) -> Unit = { pick(it, color) }
    LaunchedEffect(names) { offMain { Art.load(names) } }
    LaunchedEffect(names.size, limit) {
        if (names.size < limit) return@LaunchedEffect
        snapshotFlow { (scroll.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) >= names.size - 1 }.first { it }
        limit += 120
    }
    LazyVerticalGrid(
        GridCells.FixedSize(u(52)), Modifier.weight(1f).fillMaxWidth().fadingBar(scroll).testTag("icons"), scroll, PaddingValues(horizontal = s(4)),
        verticalArrangement = Arrangement.spacedBy(s(1)), horizontalArrangement = Arrangement.spacedBy(s(1)),
    ) {
        if (names.isEmpty()) item(span = { GridItemSpan(maxLineSpan) }) { Quiet(tr("見つかりません。"), size = Size.SM) }
        items(names) { name -> GlyphCell(name, icon == name, hexOf(color), choose) }
    }
}

@Composable
private fun GlyphCell(name: String, on: Boolean, tint: Color, choose: (String) -> Unit) = Box(
    Modifier.size(u(52)).press("icon:$name", name, corner = Round.md) { choose(name) }
        .border(1.dp, if (on) C.foreground else Color.Transparent, RoundedCornerShape(Round.md)).semantics { selected = on },
    contentAlignment = Alignment.Center,
) { Icon(name, size = u(36), tint = tint) }

fun hexOf(color: String): Color = palette.firstOrNull { it.first == color }?.let { hex(it.second) } ?: C.foreground

@Composable
fun Swatch(color: Color, on: Boolean, tip: String, size: Dp = u(24), run: () -> Unit) = Box(
    Modifier.size(u(40)).press("color:$tip", tip, active = C.secondaryHover, corner = Round.md, run = run)
        .border(1.dp, if (on) C.foreground else Color.Transparent, RoundedCornerShape(Round.md)).semantics { selected = on },
    contentAlignment = Alignment.Center,
) { Box(Modifier.size(size).clip(CircleShape).background(color)) }

fun Mobile.moveTasks(ids: List<String>, done: () -> Unit = {}) = layers.dialog(tr("タスクを移動")) { layer ->
    val places = view(this@moveTasks, screen("places"))?.rows("rows") ?: return@dialog
    Stack(gap = s(.5f)) {
        for (place in places) PlaceRow(place) {
            layers.close(layer)
            act("move", "ids" to ids, "workspace" to place.text("id").ifEmpty { null }) {
                window.picked.clear()
                done()
            }
        }
    }
}

fun Mobile.linkTask(id: String) = layers.dialog(tr("ほかのワークスペースと同期")) { layer ->
    val places = view(this@linkTask, screen("linkable", "id" to id))?.rows("rows") ?: return@dialog
    if (places.isEmpty()) Quiet(tr("同期できるワークスペースがありません。"), size = Size.SM)
    val same = places.filter { it.optBoolean("same") }
    val rest = places.filter { !it.optBoolean("same") }
    val chips: @Composable (List<JSONObject>) -> Unit = { rows ->
        Wrap(gap = s(1)) {
            for (place in rows) Chip(place.text("name"), false) {
                layers.close(layer)
                act("link", "id" to id, "workspace" to place.text("id"))
            }
        }
    }
    if (same.isNotEmpty()) {
        Quiet(tr("基準日が同じ"), size = Size.SM)
        chips(same)
        if (rest.isNotEmpty()) Quiet(tr("その他"), size = Size.SM)
    }
    if (rest.isNotEmpty()) chips(rest)
}

fun Mobile.bulkDue(ids: List<String>) = layers.dialog(tr("期限をまとめて変更")) { layer ->
    var value by remember { mutableStateOf("") }
    val save = { due: String ->
        layers.close(layer)
        act("bulk", "ids" to ids, "to" to json("due" to due.ifEmpty { null }))
        Unit
    }
    DatePicker(this@bulkDue, value, JSONObject(), clear = false) { value = it }
    Wrap(Modifier.fillMaxWidth(), end = true) {
        Btn(tr("キャンセル")) { layers.close(layer) }
        Btn(tr("期限なしにする")) { save("") }
        Btn(tr("変更する"), fill = Fill.Primary, enabled = value.isNotEmpty()) { save(value) }
    }
}

fun Mobile.bulkPeople(ids: List<String>) = layers.dialog(tr("担当者をまとめて変更")) { layer ->
    var mode by remember { mutableIntStateOf(0) }
    val chosen = remember { mutableStateListOf<String>() }
    val scope = window.place.takeIf { it.kind == "list" }?.id ?: "all"
    val people = view(this@bulkPeople, screen("list", "scope" to scope, "limit" to 0))?.rows("everyone").orEmpty()
    Row(horizontalArrangement = Arrangement.spacedBy(s(1))) { listOf(tr("追加"), tr("外す"), tr("置き換え")).forEachIndexed { at, name -> Chip(name, mode == at) { mode = at } } }
    Wrap(gap = s(1)) {
        for (person in people) {
            val id = person.text("id")
            Chip(person.text("name"), id in chosen) { if (id in chosen) chosen.remove(id) else chosen.add(id) }
        }
    }
    Foot {
        Btn(tr("キャンセル")) { layers.close(layer) }
        Btn(tr("変更する"), fill = Fill.Primary) {
            layers.close(layer)
            act("bulk", "ids" to ids, "to" to json("people" to json("mode" to mode, "ids" to chosen.toList())))
        }
    }
}

fun Mobile.bulkLabels(ids: List<String>) = layers.dialog(tr("ラベルをまとめて変更")) { layer ->
    var add by remember { mutableStateOf(true) }
    var text by remember { mutableStateOf("") }
    val save = {
        layers.close(layer)
        act("bulk", "ids" to ids, "to" to json("labels" to json("add" to add, "text" to text)))
        Unit
    }
    layer.Holds(text.isNotEmpty())
    Row(horizontalArrangement = Arrangement.spacedBy(s(1))) {
        Chip(tr("追加"), add) { add = true }
        Chip(tr("外す"), !add) { add = false }
    }
    Entry(text, { text = it }, Modifier.fillMaxWidth(), tip = tr("ラベル"), done = save)
    Foot {
        Btn(tr("キャンセル")) { layers.close(layer) }
        Btn(tr("変更する"), fill = Fill.Primary, enabled = text.isNotBlank(), run = save)
    }
}

@Composable
fun Opener(value: String, icon: String = "", tag: String = value, modifier: Modifier = Modifier, hug: Boolean = false, face: (@Composable () -> Unit)? = null, run: () -> Unit) = Row(
    modifier.then(if (hug) Modifier else Modifier.fillMaxWidth()).heightIn(min = s(8)).press(tag, active = if (icon.isEmpty()) C.pressed else C.muted, corner = Round.md, run = run)
        .edge(1.dp, C.input, RoundedCornerShape(Round.md))
        .padding(horizontal = if (face == null) s(3) else s(2)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    face?.invoke()
    if (icon.isNotEmpty()) Icon(icon, size = rem(.875f), tint = C.mutedText)
    Txt(value, Modifier.weight(1f, !hug), lines = 1)
    Icon("chevron-right", size = rem(.875f), tint = C.mutedText)
}

@Composable
fun DateField(value: String, tag: String, open: (Rect) -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        Modifier.keep { bounds = it }.heightIn(min = s(6)).press(tag, active = C.pressed, corner = Round.md) { open(bounds) }.padding(horizontal = s(2)),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Txt(value.ifEmpty { tr("未設定") }.replace('-', '/'), color = if (value.isEmpty()) C.mutedText else ink(), lines = 1)
    }
}

fun Mobile.spaceSettings(id: String) {
    val name = space(id)?.text("name") ?: return
    layers.dialog(tr("「{name}」の設定", "name" to name), bare = true) { layer ->
        val m = this@spaceSettings
        val shown = view(m, screen("space", "id" to id)) ?: return@dialog
        val scroll = rememberScrollState()
        val start = remember { shown }
        var date by remember { mutableStateOf(start.text("date")) }
        val people = remember { mutableStateListOf<String>().apply { addAll(start.rows("people").filter { it.optBoolean("on") }.map { it.text("id") }) } }
        val links = remember { mutableStateListOf<String>().apply { addAll(start.rows("links").filter { it.optBoolean("on") }.map { it.text("id") }) } }
        val due = start.obj("due")
        var kind by remember { mutableStateOf(due.text("kind")) }
        var days by remember { mutableStateOf(due.text("days")) }
        var fixed by remember { mutableStateOf(due.text("date")) }
        var time by remember { mutableStateOf(due.text("time")) }
        var priority by remember { mutableStateOf(start.text("priority")) }
        var labels by remember { mutableStateOf(start.text("labels")) }
        var body by remember { mutableStateOf(start.text("description")) }
        var folder by remember { mutableStateOf(start.text("folder")) }
        val toggle = { list: MutableList<String>, item: String -> if (item in list) list.remove(item) else list.add(item) }
        fun on(rows: String) = start.rows(rows).filter { it.optBoolean("on") }.map { it.text("id") }.toSet()
        layer.Holds(
            date != start.text("date") || people.toSet() != on("people") || links.toSet() != on("links") || kind != due.text("kind") ||
                days != due.text("days") || fixed != due.text("date") || time != due.text("time") || priority != start.text("priority") ||
                labels != start.text("labels") || body != start.text("description") || folder != start.text("folder"),
        )
        Column(Modifier.weight(1f, false).fadingBar(scroll).verticalScroll(scroll).padding(horizontal = s(4)), Arrangement.spacedBy(s(3))) {
            Part(tr("基準日")) { DateField(date, "space-date") { m.pickDate(it, date, JSONObject()) { next -> date = next } } }
            Box(Modifier.fillMaxWidth().height(1.dp).background(C.border))
            Part(tr("担当者")) {
                if (start.rows("people").isEmpty()) Quiet(tr("担当者はまだいません。"), size = Size.SM)
                Wrap(gap = s(1)) { for (person in start.rows("people")) Chip(person.text("name"), person.text("id") in people) { toggle(people, person.text("id")) } }
            }
            Part(tr("期限")) {
                Wrap(gap = s(1)) { for (choice in start.rows("dues")) Chip(choice.text("name"), kind == choice.text("value")) { kind = choice.text("value") } }
                if (kind != "relative" && kind != "fixed") Spacer(Modifier)
                if (kind == "relative") {
                    Quiet(tr("基準日からの日数と時刻"), size = Size.SM)
                    Entry(days, { days = it }, Modifier.fillMaxWidth(), "0", tr("日数"), kind = androidx.compose.ui.text.input.KeyboardType.Text)
                    Entry(time, { time = it }, Modifier.fillMaxWidth(), "18:00", tr("時刻"))
                }
                if (kind == "fixed") DateField(listOf(fixed, time).filter { it.isNotEmpty() }.joinToString(" "), "space-due") { at ->
                    m.pickDate(at, listOf(fixed, time).filter { it.isNotEmpty() }.joinToString(" "), JSONObject()) { next ->
                        fixed = next.substringBefore(' ')
                        time = next.substringAfter(' ', "")
                    }
                }
            }
            Part(tr("優先度")) { Wrap(gap = s(1)) { for (choice in start.rows("priorities")) Chip(choice.text("name"), priority == choice.text("value")) { priority = choice.text("value") } } }
            Part(tr("ラベル")) { Entry(labels, { labels = it }, Modifier.fillMaxWidth(), tr("「、」で区切って入力"), tr("ラベル")) }
            Part(tr("説明の雛形")) { Entry(body, { body = it }, Modifier.fillMaxWidth().heightIn(min = u(96)), tr("説明の雛形"), lines = 3) }
            Part(tr("スキル")) { Opener(shown.text("rules"), "scroll-text", "space-rules") { m.automation("rule", id) } }
            Row(horizontalArrangement = Arrangement.spacedBy(s(2))) {
                Part(tr("ルーティン"), Modifier.weight(1f)) { Opener(shown.text("routines"), "calendar-clock", "space-routines") { m.automation("routine", id) } }
                Part(tr("定時タスク"), Modifier.weight(1f)) { Opener(shown.text("schedules"), "alarm-clock", "space-schedules") { m.automation("schedule", id) } }
            }
            Part(tr("所要時間の基準")) { Select(shown.text("basis"), tag = "space-basis", icon = "timer", small = true) { m.menuOf(it, "workspace_basis", "id" to id) } }
            if (start.optBoolean("terminal")) Part(tr("ターミナルのフォルダー")) { Entry(folder, { folder = it }, Modifier.fillMaxWidth(), "~/work/project", tr("ターミナルのフォルダー")) }
            if (start.rows("links").isNotEmpty()) Part(tr("同期するワークスペース")) {
                Wrap(gap = s(1)) { for (place in start.rows("links")) Chip(place.text("name"), place.text("id") in links) { toggle(links, place.text("id")) } }
            }
        }
        Box(Modifier.padding(horizontal = s(4))) { Foot {
            Plain(tr("キャンセル"), tall = true) { layers.close(layer) }
            Btn(tr("保存"), fill = Fill.Primary) {
                act(
                    "save_space", "id" to id, "date" to date, "people" to people.toList(), "links" to links.toList(), "due" to kind, "days" to days,
                    "fixed" to fixed, "time" to time, "priority" to priority.toIntOrNull(), "labels" to labels, "description" to body,
                    "before" to start.obj("before"), "folder" to folder.takeIf { it != start.text("folder") },
                ) { layers.close(layer) }
            }
        } }
    }
}

@Composable
fun Part(name: String, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) = Column(modifier, Arrangement.spacedBy(s(1))) {
    Txt(name)
    content()
}

fun Mobile.tickets(id: String) = layers.dialog(tr("完了チケット")) {
    val m = this@tickets
    val shown = view(m, screen("tickets", "id" to id)) ?: return@dialog
    val who = shown.rows("who")
    var person by remember { mutableStateOf(who.first().text("id")) }
    var made by remember { mutableStateOf<JSONObject?>(null) }
    Stack(gap = s(1)) {
        Txt(tr("完了にする担当者"))
        Wrap(gap = s(1)) {
            for (one in who) Chip(one.text("name"), person == one.text("id")) {
                person = one.text("id")
                made = null
            }
        }
    }
    made?.let { ticket ->
        Stack(Modifier.fillMaxWidth().clip(RoundedCornerShape(Round.md)).background(C.secondary).padding(s(2)), s(1)) {
            Txt(tr("発行しました。チケットは今だけ表示されます。"))
            Txt(ticket.text("secret"), Modifier.testTag("ticket"), mono = true)
            Quiet(tr("使い方: malakt-mahoz redeem <チケット> --message \"完了報告\"　（{until} まで有効）", "until" to ticket.text("until")), size = Size.SM)
            Btn(tr("コピー"), size = Big.S) { m.copy(ticket.text("secret")) }
        }
    }
    val active = shown.optInt("active")
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2)), Alignment.CenterVertically) {
        Quiet(tr("未使用のチケット: {n} 枚", "n" to active), Modifier.weight(1f), Size.SM)
        if (active > 0) Btn(tr("すべて取り消す"), size = Big.S) { act("revoke_tickets", "id" to id) { made = null } }
        Btn(tr("発行"), fill = Fill.Primary) { act("issue_ticket", "id" to id, "person" to person.ifEmpty { null }) { made = it } }
    }
}

fun Mobile.notices() = layers.dialog(tr("通知"), bare = true) { layer ->
    val m = this@notices
    val notices = view(m, screen("notices")) ?: return@dialog
    val rows = notices.rows("rows")
    var fresh by remember { mutableStateOf(emptySet<String>()) }
    var opened by remember { mutableStateOf("") }
    var gone by remember { mutableStateOf(emptySet<String>()) }
    fun remove(id: String) {
        gone += id
        m.run {
            try {
                m.send(edit("remove_notice", "id" to id))
                m.load()
            } catch (failure: Exception) {
                gone -= id
                throw failure
            }
        }
    }
    LaunchedEffect(Unit) {
        fresh = rows.filter { it.optBoolean("unread") }.map { it.text("id") }.toSet()
        if (notices.optInt("unread") > 0) m.act("read_notices")
    }
    val ids = rows.map { it.text("id") }
    LaunchedEffect(ids) { gone = gone.filter { it in ids }.toSet() }
    val scroll = rememberScrollState()
    val left = rows.filter { it.text("id") !in gone }
    if (left.isEmpty()) Quiet(notices.text("empty"), Modifier.padding(horizontal = s(4)), Size.SM)
    Column(
        Modifier.weight(1f, false).heightIn(max = u(420)).fadingBar(scroll).verticalScroll(scroll).padding(horizontal = s(4)),
    ) {
        var heading = ""
        for (notice in left) key(notice.text("id")) {
            val id = notice.text("id")
            val new = notice.optBoolean("unread") || id in fresh
            val section = if (new) notices.text("new") else notice.text("day")
            if (section != heading) {
                heading = section
                Quiet(section, Modifier.padding(start = s(2), top = s(2)))
            }
            val full = if (notice.isNull("full")) "" else notice.text("full")
            val ink = if (new) C.foreground else C.mutedText
            Flicked(remove = { remove(id) }) {
                Row(
                    Modifier.fillMaxWidth().press("notice:$id", base = Color.Transparent, active = C.secondaryHover, corner = Round.md) {
                        m.act("read_notice", "id" to id)
                        if (full.isNotEmpty()) {
                            opened = if (opened == id) "" else id
                        } else {
                            layers.close(layer)
                            notice.optJSONObject("go")?.let { m.go(it) }
                        }
                    }.semantics { customActions = listOf(CustomAccessibilityAction(tr("削除")) { remove(id); true }) }.padding(horizontal = s(2), vertical = s(1)),
                    Arrangement.spacedBy(s(2)),
                ) {
                    Box(Modifier.padding(top = s(2)).size(s(1.5f)).clip(CircleShape).background(if (new) C.primary else Color.Transparent))
                    Box(Modifier.width(s(6))) {
                        Icon(notice.text("icon"), size = s(4), tint = if (full.isEmpty()) C.mutedText else C.danger)
                    }
                    Column(Modifier.weight(1f)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(s(2))) {
                            Txt(notice.text("title"), Modifier.weight(1f).alignByBaseline(), color = ink, lines = if (opened == id) Int.MAX_VALUE else 1)
                            if (!notice.isNull("many")) Box(Modifier.alignByBaseline().clip(CircleShape).background(C.danger).padding(horizontal = s(2))) {
                                Txt(notice.optInt("many").toString(), color = C.dangerText)
                            }
                            Quiet(notice.text(if (new) "stamp" else "clock"), Modifier.alignByBaseline())
                        }
                        if (opened == id) {
                            if (notice.text("body").isNotEmpty()) Txt(notice.text("body"), color = ink)
                            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1), Alignment.End)) {
                                if (!notice.isNull("place")) Btn(notice.text("place_name"), size = Big.S) { m.settings(notice.text("place")) }
                                Btn(icon = "copy", fill = Fill.Ghost, size = Big.S, tip = tr("コピー")) { m.copy(full) }
                            }
                        } else if (notice.text("summary").isNotEmpty()) Quiet(notice.text("summary"), lines = 1)
                    }
                }
            }
        }
    }
}

fun Mobile.unfinished() = layers.dialog(tr("書きかけ"), bare = true) { layer ->
    val m = this@unfinished
    val left = m.drafts.left.toList()
    var shown by remember { mutableStateOf(emptyList<JSONObject>()) }
    var going by remember { mutableStateOf(false) }
    LaunchedEffect(left) {
        if (left.isEmpty()) return@LaunchedEffect layers.close(layer)
        try { shown = m.read(native("earlier", "drafts" to left)).rows("drafts") } catch (failure: Exception) { m.fail(failure.message.orEmpty()) }
    }
    val scroll = rememberScrollState()
    Column(
        Modifier.weight(1f, false).heightIn(max = u(520)).fadingBar(scroll).verticalScroll(scroll).padding(horizontal = s(4)),
        Arrangement.spacedBy(s(3)),
    ) {
        left.zip(shown).forEachIndexed { index, (draft, about) ->
            Card {
                Txt(about.text("title"), lines = 1)
                for (row in about.rows("rows")) Stack(gap = s(.5f)) {
                    FieldLabel(row.text("name"))
                    Txt(row.text("text"))
                }
                Line {
                    Push()
                    Btn(tr("破棄"), size = Big.S, tag = "draft-drop:$index", enabled = !going) { m.attempt { m.drafts.drop(draft) } }
                    Btn(tr("続ける"), fill = Fill.Primary, size = Big.S, tag = "draft-go:$index", enabled = !going) {
                        going = true
                        m.run {
                            try {
                                val made = m.send(native("resume", "draft" to draft))
                                m.drafts.drop(draft)
                                m.load()
                                val id = made.text("id")
                                layers.close(layer)
                                when (made.text("kind")) {
                                    "task" -> { m.window.menu = false; m.window.task = id }
                                    "workspace" -> m.window.go(Place("list", id))
                                    "bot" -> m.window.go(Place("bot", id))
                                    "artifact" -> m.window.go(Place("artifact", id))
                                    else -> {}
                                }
                            } finally { going = false }
                        }
                    }
                }
            }
        }
    }
}

fun Mobile.history(id: String) = layers.dialog(tr("変更履歴"), u(600), bare = true) {
    val history = view(this@history, screen("history", "id" to id)) ?: return@dialog
    val rows = history.rows("rows")
    val scroll = rememberScrollState()
    Column(
        Modifier.weight(1f, false).heightIn(max = u(520)).fadingBar(scroll).verticalScroll(scroll).padding(horizontal = s(4)),
        Arrangement.spacedBy(s(3)),
    ) {
        if (rows.isEmpty()) Quiet(history.text("empty"), size = Size.SM)
        for (row in rows) HistoryRow(row, history.text("same"))
        if (history.text("older").isNotEmpty()) Quiet(history.text("older"), Modifier.fillMaxWidth().edge(1.dp, C.border, RoundedCornerShape(Round.md)).padding(horizontal = s(3), vertical = s(2)))
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HistoryRow(row: JSONObject, same: String) =
    Stack(Modifier.fillMaxWidth().panel(C.secondary.copy(alpha = .4f), C.border, Round.lg).padding(s(3)), s(1.5f)) {
        FlowRow(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            Txt(row.text("name"), Modifier.padding(end = s(3)), bold = true)
            Quiet(row.text("time"), size = Size.SM, lines = 1)
        }
        row.optJSONObject("who")?.let { who ->
            Line(gap = s(1.5f)) {
                Speaker(who, if (who.has("motion")) u(24) else s(6))
                Txt(who.text("name"), size = Size.XS, bold = true, lines = 1)
            }
        }
        val fields = row.rows("fields")
        if (fields.isEmpty()) Quiet(same)
        else Stack(Modifier.fillMaxWidth()) { for (field in fields) ChangeCard(field) }
    }

@Composable
private fun ChangeCard(field: JSONObject) {
    val tone = C.tone(field.text("tone"))
    Stack(Modifier.fillMaxWidth().panel(C.popover, C.border, Round.md).padding(s(2)), s(1.5f)) {
        Line {
            Box(Modifier.clip(CircleShape).background(tone.copy(alpha = .15f)).padding(horizontal = s(1.5f))) { Txt(field.text("kind"), size = Size.XS, color = tone, bold = true, lines = 1) }
            Txt(field.text("name"), size = Size.XS, bold = true)
        }
        for (block in field.rows("blocks")) DiffBlock(block)
    }
}

@Composable
private fun DiffBlock(block: JSONObject) {
    val tone = C.tone(block.text("tone"))
    val text = androidx.compose.ui.text.buildAnnotatedString {
        for (part in block.rows("parts")) {
            if (part.optBoolean("mark")) pushStyle(androidx.compose.ui.text.SpanStyle(tone, background = tone.copy(alpha = .2f)))
            append(part.text("text"))
            if (part.optBoolean("mark")) pop()
        }
    }
    Box(Modifier.fillMaxWidth().panel(tone.copy(alpha = .05f), tone.copy(alpha = .3f), Round.md).padding(horizontal = s(2.5f), vertical = s(1.5f))) {
        androidx.compose.foundation.text.selection.SelectionContainer { androidx.compose.foundation.text.BasicText(text, style = style(Size.XS, C.foreground)) }
    }
}

fun Mobile.changeStatus(id: String) = layers.dialog(tr("状態を変更")) { layer ->
    val m = this@changeStatus
    val task = view(m, screen("task", "id" to id)) ?: return@dialog
    val names = listOf("needs_action" to tr("未着手"), "in_process" to tr("進行中"), "completed" to tr("完了"), "cancelled" to tr("中止"))
    var next by remember { mutableStateOf(if (task.optBoolean("closed")) names[0].first else names[2].first) }
    val key = "status:$id"
    val send = {
        act("status", "id" to id, "status" to next, "body" to m.drafts[key]) { done ->
            m.drafts[key] = ""
            layers.close(layer)
            m.said(id, done)
        }
        Unit
    }
    Txt(tr("新しい状態"), bold = true)
    Wrap(gap = s(1)) { for ((value, name) in names) Chip(name, next == value) { next = value } }
    Txt(if (next == names[2].first) tr("完了報告（任意）") else tr("コメント（任意）"), bold = true)
    Composer(m, key, task.rows("mentions"), "")
    Foot {
        Btn(tr("キャンセル")) { layers.close(layer) }
        Btn(tr("{status}にする", "status" to names.first { it.first == next }.second), fill = Fill.Primary, tag = "status-submit", run = send)
    }
}

fun Mobile.stats(scope: String) = layers.dialog(when (scope) {
    "all" -> tr("すべてのタスクの統計")
    "unfiled" -> tr("未所属のタスクの統計")
    else -> tr("「{name}」の統計", "name" to space(scope)?.text("name"))
}, u(760)) {
    val m = this@stats
    var period by remember { mutableStateOf(JSONObject()) }
    val stats = view(m, screen("stats", "scope" to scope).merged(period)) ?: return@dialog
    Stack(Modifier.fillMaxWidth().padding(bottom = s(1)), s(4)) {
        Wrap(gap = s(2)) {
            Wrap(gap = s(1)) { for (choice in stats.rows("periods")) Chip(choice.text("name"), choice.optBoolean("on")) { period = choice.obj("set") } }
            Select(stats.text("basis"), tag = "stats-basis", icon = "timer", small = true, whole = true) { at -> stats.obj("basisMenu").let { menu -> m.menuOf(at, menu.text("of"), "id" to menu.text("id")) } }
        }
        Stack(Modifier.fillMaxWidth().padding(end = s(3)), s(4)) {
            Stack(Modifier.fillMaxWidth()) {
                for (group in stats.grid("tiles")) Flex(group.map { u(120) }, Modifier.fillMaxWidth(), s(2), true) {
                    for (tile in group) Column(Modifier.edge(1.dp, C.border, RoundedCornerShape(Round.md)).padding(s(3)), Arrangement.spacedBy(s(.5f))) {
                        Quiet(tile.text("name"))
                        Txt(tile.text("value"), size = Size.XL)
                        if (tile.text("note").isNotEmpty()) Quiet(tile.text("note"))
                    }
                }
            }
            val charts = stats.rows("charts")
            if (charts.isNotEmpty()) Stack(Modifier.fillMaxWidth(), s(3)) {
                Wrap(gap = s(4)) {
                    for (mark in stats.rows("legend")) Line(gap = s(1.5f)) {
                        Box(Modifier.size(u(10)).clip(RoundedCornerShape(u(2))).background(barTone(mark.text("tone"))))
                        Quiet(mark.text("name"))
                    }
                }
                Bars(charts.first())
                Flex(charts.drop(1).map { u(220) }, Modifier.fillMaxWidth(), s(6), true) { for (chart in charts.drop(1)) Bars(chart) }
            }
            for (table in stats.optJSONArray("tables")?.let { list -> List(list.length()) { list.getJSONArray(it) } }.orEmpty()) StatTable(table)
        }
    }
}

@Composable
private fun barTone(tone: String) = if (tone == "muted") C.mutedText.copy(alpha = C.mutedText.alpha * .35f) else C.tone(tone)

@Composable
private fun Bars(chart: JSONObject) = Stack(Modifier.fillMaxWidth(), s(1.5f)) {
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2))) {
        Txt(chart.text("name"), Modifier.weight(1f).alignByBaseline())
        Quiet(chart.text("mostLabel"), Modifier.alignByBaseline())
    }
    val bars = chart.rows("bars")
    val most = chart.optInt("most").coerceAtLeast(1)
    val high = u(88) - 1.dp
    Row(Modifier.fillMaxWidth().bottomLine().height(high), Arrangement.spacedBy(u(2)), Alignment.Bottom) {
        for (bar in bars) Column(Modifier.weight(1f).clip(RoundedCornerShape(topStart = u(4), topEnd = u(4))), Arrangement.spacedBy(u(2))) {
            for ((count, tone) in listOf(bar.optInt("plain") to "muted", bar.optInt("over") to "danger", bar.optInt("within") to "success")) {
                if (count > 0) Box(Modifier.fillMaxWidth().height(high * count / most).background(barTone(tone)))
            }
        }
    }
    val step = ((bars.size + 7) / 8).coerceAtLeast(1)
    val rows = if (step == 1 && bars.size > 4 && LocalConfiguration.current.screenWidthDp < 600) 2 else 1
    Stack(Modifier.fillMaxWidth(), 0.dp) {
        for (line in 0 until rows) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(u(2))) {
            bars.forEachIndexed { at, bar ->
                val show = (bars.lastIndex - at) % step == 0 && at % rows == line
                Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                    Quiet(if (show) bar.text("name") else "", Modifier.wrapContentWidth(unbounded = true), lines = 1)
                }
            }
        }
    }
}

private fun scaled(width: Dp) = rem(width.value / 17.6f)

@Composable
private fun StatTable(table: org.json.JSONArray) {
    val widths = listOf(70, 120, 120, 110)
    Column(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
        for (at in 0 until table.length()) {
            val row = table.getJSONArray(at).let { cells -> List(cells.length()) { cells.getString(it) } }
            val head = at == 0
            Row(Modifier.bottomLine().padding(vertical = s(1)), verticalAlignment = Alignment.CenterVertically) {
                val size = if (head) Size.XS else Size.SM
                val color = if (head) C.mutedText else ink()
                Txt(row.first(), Modifier.width(scaled(u(110))), size, color, head)
                row.drop(1).forEachIndexed { cell, text -> Txt(text, Modifier.width(scaled(u(widths[cell]) * .8f)), size, color, head, align = TextAlign.End) }
            }
        }
    }
}

@Composable
private fun Flicked(remove: () -> Unit, content: @Composable () -> Unit) {
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    var slide by remember { mutableFloatStateOf(0f) }
    var high by remember { mutableFloatStateOf(1f) }
    var wide by remember { mutableIntStateOf(0) }
    suspend fun settle(to: Float) = animate(slide, to, animationSpec = tween(Look.span(200), easing = Quint)) { value, _ -> slide = value }
    Box(
        Modifier.fillMaxWidth().onSizeChanged { wide = it.width }.layout { inner, limits ->
            val shown = inner.measure(limits)
            layout(shown.width, (shown.height * high).roundToInt()) { shown.place(0, 0) }
        }.clipToBounds().pulls({ right -> !right }, { slide = minOf(0f, it) }) { far, speed ->
            scope.launch {
                if (!density.flung(-far, -speed)) return@launch settle(0f)
                settle(-wide.toFloat())
                animate(1f, 0f, animationSpec = tween(Look.span(200), easing = Quint)) { value, _ -> high = value }
                remove()
            }
        },
    ) {
        if (slide < 0f) Box(Modifier.matchParentSize(), Alignment.CenterEnd) {
            Box(
                Modifier.fillMaxHeight().width(with(density) { (-slide).toDp() }).clip(RoundedCornerShape(Round.md)).background(C.danger),
                Alignment.Center,
            ) { Icon("trash", size = s(4), tint = C.dangerText) }
        }
        Box(Modifier.offset { IntOffset(slide.roundToInt(), 0) }) { content() }
    }
}
