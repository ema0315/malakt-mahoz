package app.malakt.mobile

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size as Extent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.json.JSONObject

@Composable
fun Flex(mins: List<Dp>, modifier: Modifier = Modifier, gap: Dp = s(3), even: Boolean = false, content: @Composable () -> Unit) = Layout(content, modifier) { items, limits ->
    val space = gap.roundToPx()
    val wide = limits.maxWidth
    val least = mins.map { it.roundToPx().coerceAtMost(wide) }
    val lines = mutableListOf<List<Int>>()
    var line = mutableListOf<Int>()
    var used = 0
    for (at in items.indices) {
        val more = least[at] + if (line.isEmpty()) 0 else space
        if (line.isNotEmpty() && used + more > wide) {
            lines += line
            line = mutableListOf()
            used = 0
        }
        used += least[at] + if (line.isEmpty()) 0 else space
        line += at
    }
    if (line.isNotEmpty()) lines += line
    val placed = lines.map { row ->
        var room = wide - space * (row.size - 1)
        val fixed = mutableSetOf<Int>()
        while (true) {
            val share = room / (row.size - fixed.size).coerceAtLeast(1)
            val wider = row.filter { it !in fixed && least[it] > share }
            if (wider.isEmpty()) break
            for (at in wider) {
                fixed += at
                room -= least[at]
            }
        }
        val share = room / (row.size - fixed.size).coerceAtLeast(1)
        val widths = row.map { at -> if (at in fixed) least[at] else share }
        val high = if (even) row.indices.maxOf { items[row[it]].maxIntrinsicHeight(widths[it]) } else 0
        row.mapIndexed { index, at -> items[at].measure(Constraints(widths[index], widths[index], high)) }
    }
    val highs = placed.map { row -> row.maxOf { it.height } }
    layout(wide, highs.sum() + space * (highs.size - 1).coerceAtLeast(0)) {
        var top = 0
        placed.forEachIndexed { index, row ->
            var left = 0
            for (item in row) {
                item.place(left, top + highs[index] - item.height)
                left += item.width + space
            }
            top += highs[index] + space
        }
    }
}

fun Modifier.slice(first: Boolean, last: Boolean): Modifier {
    val fill = glass(C.popover)
    val line = C.border
    val corner = Round.lg
    val plain = Look.scene.isEmpty()
    val dark = Look.dark
    val shape = RoundedCornerShape(if (first) corner else 0.dp, if (first) corner else 0.dp, if (last) corner else 0.dp, if (last) corner else 0.dp)
    return drawBehind {
        val far = corner.toPx() * 2
        val out = 8.dp.toPx()
        val top = if (first) 0f else -far
        val bottom = if (last) size.height else size.height + far
        val radius = CornerRadius(corner.toPx())
        clipRect(-out, if (first) -out else 0f, size.width + out, if (last) size.height + out else size.height) {
            if (plain) for (step in 1..3) {
                val grow = step.dp.toPx() * .7f
                drawRoundRect(
                    Color.Black.copy(alpha = if (dark) .12f else .028f), Offset(-grow * .6f, top + 1.dp.toPx() - grow * .4f),
                    Extent(size.width + grow * 1.2f, bottom - top + grow), CornerRadius(corner.toPx() + grow),
                )
            }
            drawRoundRect(if (plain) fill.copy(alpha = 1f) else fill, Offset(0f, top), Extent(size.width, bottom - top), radius)
            val thin = 1.dp.toPx()
            drawRoundRect(line, Offset(thin / 2, top + thin / 2), Extent(size.width - thin, bottom - top - thin), radius, Stroke(thin))
        }
    }.clip(shape).padding(horizontal = 1.dp)
}

@Composable
fun ListPage(m: Mobile, window: Window, scope: String) {
    val query = window.query(scope)
    val list = view(m, screen("list", "scope" to scope).merged(query)) ?: return
    val state = rememberLazyListState()
    val rows = list.rows("rows")
    val add = { m.newTask(window, scope) }
    val cards = Look.cards
    val keyed = { row: JSONObject -> row.text("kind") + row.text("id") + row.optInt("depth") }
    val top = when {
        window.picked.isNotEmpty() -> "bulk"
        list.strings("faults").isNotEmpty() -> "faults"
        rows.isEmpty() -> "empty"
        else -> keyed(rows.first())
    }
    val bottom = if (m.edits) "quick" else rows.lastOrNull()?.let(keyed) ?: "empty"
    val framed: @Composable (String) -> Modifier = { key -> if (cards) Modifier.card() else Modifier.slice(key == top, key == bottom) }
    val pointed = if (m.tutorial.text("task") != "complete") null
    else rows.firstOrNull { it.text("kind") != "folder" && !it.optBoolean("closed") }?.text("id")
    LaunchedEffect(list, window.place) { if (window.place == Place("list", scope)) window.picked.retainAll(list.strings("visible").toSet()) }
    LaunchedEffect(state.canScrollForward, rows.size, m.tutorial.text("task")) {
        if (!state.canScrollForward && list.optBoolean("more") && m.tutorial.text("task") != "add") window.ask(scope, json("limit" to query.optInt("limit", 60) + 60))
    }
    val aim = m.tutorialAim && m.tutorial.text("task") == "add" && window.place == Place("list", scope)
    LaunchedEffect(aim) {
        if (!aim) return@LaunchedEffect
        withFrameNanos {}
        try {
            state.animateScrollToItem(state.layoutInfo.totalItemsCount - 1)
        } finally {
            m.tutorialAim = false
        }
    }
    Column(Modifier.fillMaxSize().clearOfKeys().testTag("list")) {
        Box(Modifier.weight(1f)) {
            LazyColumn(
                Modifier.fillMaxSize().fadingBar(state), state,
                PaddingValues(start = EDGE, end = EDGE, top = s(1.5f), bottom = 90.dp), verticalArrangement = Arrangement.spacedBy(if (cards) s(1.25f) else 0.dp),
            ) {
                if (list.rows("crumbs").isNotEmpty() || list.text("date").isNotEmpty() || list.optJSONObject("space") != null) item("head") { Box(Modifier.padding(bottom = if (cards) 0.dp else s(1.25f))) { Head(m, window, scope, list) } }
                if (window.picked.isNotEmpty()) item("bulk") { Box(framed("bulk").padding(s(2))) { BulkBar(m, window, list) } }
                val faults = list.strings("faults")
                if (faults.isNotEmpty()) item("faults") {
                    Column(Modifier.fillMaxWidth().then(framed("faults")).padding(s(2)).testTag("list-faults")) { for (fault in faults) Txt(fault, color = C.danger) }
                }
                if (rows.isEmpty()) item("empty") {
                    Column(Modifier.fillMaxWidth().then(framed("empty")).padding(vertical = s(8)), Arrangement.spacedBy(s(2)), Alignment.CenterHorizontally) {
                        Quiet(list.text("empty"), size = Size.SM)
                        if (list.optBoolean("filtered")) Btn(tr("絞り込みを解除"), size = Big.S) { window.lists[scope] = cleared(query) }
                    }
                }
                items(rows, keyed) { row ->
                    Box(if (cards) Modifier else framed(keyed(row))) {
                        if (row.text("kind") == "folder") FolderRow(m, window, scope, row, cards)
                        else Column {
                            val first = row.text("id") == pointed
                            if (first) Box(Modifier.padding(horizontal = s(3), vertical = s(1))) { TutorialHint(m, "tutorial-complete", tr("状態を押して完了にする")) }
                            TaskRow(m, window, scope, list, row, cards, if (list.optBoolean("byHand")) list.strings("visible") else emptyList(), first)
                        }
                    }
                }
                if (m.edits) item("quick") {
                    Column(framed("quick")) {
                        if (m.tutorial.text("task") == "add") Box(Modifier.padding(horizontal = s(3), vertical = s(1))) { TutorialHint(m, "tutorial-add", tr("ここに書いて Enter")) }
                        QuickAdd(m, window, scope, list)
                    }
                }
            }
            if (m.edits) Box(Modifier.align(Alignment.BottomEnd).padding(end = s(6), bottom = u(16))) {
                Box(Modifier.rise(Rise.High, 99.dp)) { Btn(icon = "plus", fill = Fill.Primary, size = Big.L, corner = 99.dp, tip = tr("新しいタスク"), tag = "fab", run = add) }
            }
        }
        Column(Modifier.foot().padding(start = EDGE, end = EDGE, bottom = s(1.5f)).card()) {
            Filters(m, window, scope, list)
            TabStrip(window, scope, list)
        }
    }
}

@Composable
private fun Modifier.card(): Modifier = framedBox(glass(C.popover))

private fun cleared(query: JSONObject) = JSONObject().also { next -> for (key in listOf("tab", "open", "sort", "descending", "quick")) if (query.has(key)) next.put(key, query.get(key)) }

fun Mobile.newTask(window: Window, scope: String) = act("add_task", "scope" to scope, "title" to "", "quick" to JSONObject()) { done ->
    window.ask(scope, json("tab" to done.text("tab")))
    naming = done.text("id")
    window.task = done.text("id")
}

@Composable
private fun Head(m: Mobile, window: Window, scope: String, list: JSONObject) {
    val space = list.optJSONObject("space")
    val import = rememberLauncherForActivityResult(OpenDocument()) { if (it != null) m.importTasks(it, scope) }
    val export = rememberLauncherForActivityResult(CreateDocument("application/zip")) { if (it != null) m.export(it, edit("export")) }
    val crumbs = list.rows("crumbs")
    Wrap(Modifier.fillMaxWidth()) {
        if (crumbs.isNotEmpty()) Crumbs(m, window, crumbs)
        if (list.text("date").isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(s(1))) {
            Quiet(tr("基準日"), size = Size.SM)
            Txt(list.text("date"), lines = 1)
        }
        Spacer(Modifier.weight(1f))
        if (space != null) Cluster {
            val id = space.text("id")
            Btn(icon = "sliders-horizontal", fill = Fill.Ghost, size = Big.S, tip = tr("タスク追加時の初期値")) { m.spaceSettings(id) }
            Btn(icon = "download", fill = Fill.Ghost, size = Big.S, tip = tr("エクスポート")) { export.launch("malakt-mahoz-${java.time.LocalDate.now()}.zip") }
            Btn(icon = "upload", fill = Fill.Ghost, size = Big.S, tip = tr("インポート")) { import.launch(arrayOf("*/*")) }
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = tr("削除")) { m.deleteWorkspace(id) }
        }
    }
}

@Composable
private fun Crumbs(m: Mobile, window: Window, crumbs: List<JSONObject>) {
    val hidden = if (crumbs.size > 4) crumbs.subList(1, crumbs.size - 2) else emptyList()
    Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(s(.5f)), Alignment.CenterVertically) {
        crumbs.forEachIndexed { index, crumb ->
            if (crumb in hidden) {
                if (crumb === hidden.first()) {
                    Icon("chevron-right", size = rem(.875f), tint = C.mutedText)
                    Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.S, tip = tr("上の階層"), place = { at ->
                        m.layers.menu(at, hidden.map { Choice(it.text("name")) { window.go(Place("list", it.text("id"))) } })
                    }) {}
                }
                return@forEachIndexed
            }
            if (index > 0) Icon("chevron-right", size = rem(.875f), tint = C.mutedText)
            val last = index == crumbs.lastIndex
            Row(
                (if (last) Modifier else Modifier.press("crumb:${crumb.text("id")}", corner = Round.md) { window.go(Place("list", crumb.text("id"))) })
                    .padding(horizontal = s(1.5f), vertical = s(.5f)),
                Arrangement.spacedBy(s(1.5f)), Alignment.CenterVertically,
            ) {
                Icon(crumb.text("icon"), size = u(14), tint = tint(crumb.text("tint"), C.foreground))
                Txt(crumb.text("name"), Modifier.widthIn(max = 240.dp), Size.BASE, if (last) ink() else C.mutedText, lines = 1)
            }
        }
    }
}

@Composable
private fun TabStrip(window: Window, scope: String, list: JSONObject) {
    val gap = s(1)
    val spare = (s(3) - s(1)) * 2
    Layout(
        {
            for (tab in list.rows("tabs")) {
                val on = tab.optBoolean("on")
                TabLook(tab.text("name"), tab.text("icon"), on, tab.optInt("count"), "list-tab:${tab.text("id")}", side = s(1)) {
                    window.ask(scope, json("tab" to tab.text("id"), "status" to ""))
                }
            }
        },
        Modifier.fillMaxWidth().padding(s(2)),
    ) { tabs, limits ->
        val natural = tabs.map { it.maxIntrinsicWidth(Constraints.Infinity) }
        val room = limits.maxWidth - natural.sum()
        val between = gap.roundToPx()
        val roomy = room >= spare.roundToPx() * tabs.size + between * maxOf(0, tabs.size - 1)
        val apart = if (roomy || room < 0) between else 0
        val placed = tabs.mapIndexed { index, tab ->
            tab.measure(Constraints(minWidth = minOf(limits.maxWidth, natural[index] + if (roomy) spare.roundToPx() else 0), maxWidth = limits.maxWidth))
        }
        var x = 0
        var y = 0
        var line = 0
        val spots = placed.map {
            if (x > 0 && x + it.width > limits.maxWidth) {
                x = 0
                y += line + between
                line = 0
            }
            val spot = x to y
            x += it.width + apart
            line = maxOf(line, it.height)
            spot
        }
        layout(limits.maxWidth, y + line) {
            placed.forEachIndexed { index, tab -> tab.place(spots[index].first, spots[index].second) }
        }
    }
}

@Composable
fun TabLook(name: String, icon: String, on: Boolean, count: Int? = null, tag: String = name, side: Dp = s(3), run: () -> Unit) {
    val mark = C.primary
    Row(
        Modifier.semantics { selected = on }.press(tag, base = if (on) C.accent else Color.Transparent, active = C.pressed, corner = Round.md, run = run)
            .drawBehind {
                if (on) drawRoundRect(mark, Offset(u(6).toPx(), size.height - u(2.5f).toPx()), Extent(size.width - u(12).toPx(), u(2.5f).toPx()), CornerRadius(u(2).toPx()))
            }.heightIn(min = 36.dp).padding(horizontal = side, vertical = s(1.5f)),
        Arrangement.spacedBy(s(1.5f), Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        if (icon.isNotEmpty()) Icon(icon, size = rem(.875f), tint = if (on) C.primary else C.mutedText)
        Txt(name, color = if (on) C.accentText else C.mutedText, bold = on, lines = 1)
        if (count != null) Txt("$count", color = C.mutedText, lines = 1)
    }
}

@Composable
private fun Filters(m: Mobile, window: Window, scope: String, list: JSONObject) {
    val query = window.query(scope)
    val filters = list.rows("filters")
    Column(Modifier.fillMaxWidth().bottomLine().padding(top = s(1.5f), bottom = s(1)), Arrangement.spacedBy(s(2))) {
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = s(3)).heightIn(min = TOUCH),
            Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
        ) {
            for (filter in filters.filter { it.text("id") != "sort" }) Row(verticalAlignment = Alignment.CenterVertically) {
                val active = filter.optBoolean("active")
                Select(if (active) "${filter.text("name")} ${filter.text("value")}" else filter.text("name"), Modifier.width(IntrinsicSize.Max), tag = "filter:${filter.text("id")}", raised = true) { at ->
                    m.setMenu(at, filter.rows("menu")) { window.ask(scope, it) }
                }
                if (filter.optBoolean("clearable") && active) Clear(filter.text("name")) { window.ask(scope, filter.obj("clear")) }
            }
        }
        Row(Modifier.padding(horizontal = s(3)), Arrangement.spacedBy(s(2)), Alignment.CenterVertically) {
            Entry(query.text("q"), { window.ask(scope, json("q" to it)) }, Modifier.weight(1f), tr("キーワード"), tr("検索"), "list-search", "search", clear = true, action = ImeAction.Search)
            filters.firstOrNull { it.text("id") == "sort" }?.let { sort ->
                Btn(icon = "arrow-up-down", fill = Fill.Ghost, tip = "${sort.text("name")} ${sort.text("value")}", tag = "filter:sort", place = { at ->
                    m.setMenu(at, sort.rows("menu")) { window.ask(scope, it) }
                }) {}
            }
        }
    }
}

@Composable
private fun Clear(name: String, run: () -> Unit) = Box(
    Modifier.size(TOUCH).press("clear:$name", tr("{name} を消す", "name" to name), corner = 99.dp, run = run), contentAlignment = Alignment.Center,
) { Icon("x", size = grip(s(3.5f)), tint = C.mutedText) }

@Composable
fun Select(
    value: String, modifier: Modifier = Modifier, tag: String = value, tip: String = "", icon: String = "", small: Boolean = false, raised: Boolean = false,
    enabled: Boolean = true, dot: Color? = null, note: String = "", whole: Boolean = false, open: (Rect) -> Unit,
) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        modifier.alpha(if (enabled) 1f else .5f).then(if (raised && Look.scene.isEmpty()) Modifier.rise(Rise.Low, Round.md) else Modifier).keep { bounds = it }
            .heightIn(min = if (small) rem(1.5f) else rem(2)).press(tag, tip, enabled, C.field, C.pressed, Round.md) { open(bounds) }
            .edge(1.dp, if (raised) C.border else C.input, RoundedCornerShape(Round.md)).padding(horizontal = if (small) s(2) else s(2.5f)),
        Arrangement.SpaceBetween, Alignment.CenterVertically,
    ) {
        Line(Modifier.weight(1f, fill = false)) {
            if (dot != null) Box(Modifier.size(s(2.5f)).clip(RoundedCornerShape(50)).background(dot))
            if (icon.isNotEmpty()) Icon(icon, size = rem(.875f), tint = C.mutedText)
            Txt(value, lines = if (whole) Int.MAX_VALUE else 1, leading = 1.25f)
            if (note.isNotEmpty()) Quiet(note, Modifier.weight(1f, fill = false), lines = 1)
        }
        if (raised) Icon("chevron-down", Modifier.padding(start = s(1)), rem(.75f), ink())
        else Icon("chevron-down", Modifier.padding(start = s(2)), rem(.875f), C.mutedText)
    }
}

@Composable
private fun BulkBar(m: Mobile, window: Window, list: JSONObject) {
    val ids = window.picked.toList()
    val all = list.strings("visible")
    val bulk = list.obj("bulk")
    val to = { change: JSONObject -> m.act("bulk", "ids" to ids, "to" to change) }
    Wrap(Modifier.fillMaxWidth().clip(RoundedCornerShape(Round.md)).background(C.secondary).padding(s(2)).testTag("bulk")) {
        Txt(tr("{count} 件を選択中", "count" to ids.size), lines = 1)
        for (status in bulk.rows("status")) Chip(status.text("name"), false) { to(json("status" to status.get("value"))) }
        for (priority in bulk.rows("priority")) Chip(priority.text("name"), false) { to(json("priority" to priority.get("value"))) }
        Btn(tr("期限"), size = Big.S) { m.bulkDue(ids) }
        Btn(tr("担当"), size = Big.S) { m.bulkPeople(ids) }
        Btn(tr("ラベル"), size = Big.S) { m.bulkLabels(ids) }
        Btn(tr("移動"), size = Big.S) { m.moveTasks(ids) }
        Btn(tr("削除"), fill = Fill.DangerFramed, size = Big.S) { m.deleteTasks(ids, list.strings("linked").any { it in ids }) }
        Btn(tr("すべて選択"), fill = Fill.Ghost, size = Big.S, tag = "pick-all", enabled = ids.size < all.size) {
            window.picked.clear()
            window.picked.addAll(all)
        }
        Btn(tr("選択を解除"), fill = Fill.Ghost, size = Big.S) { window.picked.clear() }
    }
}

@Composable
private fun FolderRow(m: Mobile, window: Window, scope: String, row: JSONObject, card: Boolean) {
    val id = row.text("id")
    val open = row.optBoolean("open")
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val fold = {
        val now = window.query(scope).strings("open")
        window.ask(scope, json("open" to if (id in now) now - id else now + id))
    }
    val go = { window.go(Place("list", id)) }
    Row(
        Modifier.fillMaxWidth().heightIn(min = u(44) * Look.rows).then(if (card) Modifier.card() else Modifier.bottomLine()).keep { bounds = it }
            .press("folder:$id", active = C.accent.copy(alpha = .6f), corner = if (card) Round.lg else 0.dp, hold = {
                m.layers.menu(bounds, listOf(Choice(tr("開く"), run = go), Choice(if (open) tr("折りたたむ") else tr("展開"), run = fold)), Corner.Free)
            }, run = go).padding(start = s(3) + u(24) * row.optInt("depth"), end = s(3)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Box(Modifier.padding(end = s(1)).size(TOUCH).press("fold:$id", if (open) tr("折りたたむ") else tr("展開"), corner = Round.md, run = fold), contentAlignment = Alignment.Center) {
            Icon(if (open) "chevron-down" else "chevron-right", size = grip(rem(.875f)), tint = C.mutedText)
        }
        Icon(row.text("icon"), size = u(14), tint = tint(row.text("tint"), C.foreground))
        Txt(row.text("name"), Modifier.weight(1f, fill = false), bold = true, lines = 1)
        Quiet("${row.optInt("count")}", size = Size.SM, lines = 1)
    }
}

@Composable
private fun TaskRow(m: Mobile, window: Window, scope: String, list: JSONObject, row: JSONObject, card: Boolean, among: List<String>, pointed: Boolean) {
    val id = row.text("id")
    val picked = id in window.picked
    val closed = row.optBoolean("closed")
    val shown = window.task == id
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Column(
        Modifier.fillMaxWidth().heightIn(min = u(64) * Look.cardRows).then(if (card) Modifier.card() else Modifier.bottomLine()).keep { bounds = it }
            .press(
                "task:$id", base = if (picked || shown) C.accent.copy(alpha = .4f) else Color.Transparent, active = C.accent.copy(alpha = .6f),
                corner = if (card) Round.lg else 0.dp, hold = { m.menuOf(bounds, "task", "id" to id, "among" to among, corner = Corner.Free) },
            ) { window.task = id }
            .padding(horizontal = s(2), vertical = s(1.5f)),
        Arrangement.spacedBy(s(1), Alignment.CenterVertically),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(s(2)), verticalAlignment = Alignment.Top) {
            Box(Modifier.width(rem(1f))) { Check(picked, tip = tr("「{title}」を選択", "title" to row.text("title")), tag = "pick:$id") { if (picked) window.picked.remove(id) else window.picked.add(id) } }
            Column(Modifier.weight(1f).padding(start = u(24) * row.optInt("depth") + if (row.optBoolean("sub")) u(16) else 0.dp), Arrangement.spacedBy(s(1))) {
                Row(horizontalArrangement = Arrangement.spacedBy(s(2)), verticalAlignment = Alignment.CenterVertically) {
                    if (m.handed(id).optBoolean("busy")) Spinner(rem(.875f))
                    Txt(row.text("title"), Modifier.weight(1f, fill = false), color = if (closed) C.mutedText else ink(), bold = true, strike = closed)
                    if (row.optBoolean("readonly")) Icon("lock", size = u(12), tint = C.mutedText)
                    if (row.optBoolean("repeat")) Icon("repeat", size = rem(.75f), tint = C.mutedText)
                }
                Wrap(gap = s(1)) {
                    for (cell in row.rows("cells")) key(cell.text("id")) {
                        ColumnCell(m, id, cell, pointed, { at -> m.setMenu(at, list.obj("columnMenus").rows(cell.text("id"))) { window.ask(scope, it) } }) {
                            window.comment = it
                            window.task = id
                        }
                    }
                }
                Marks(window, row)
            }
        }
    }
}

@Composable
private fun ColumnCell(m: Mobile, id: String, cell: JSONObject, pointed: Boolean, hold: (Rect) -> Unit, comment: (String) -> Unit) {
    val text: @Composable () -> Unit = { Quiet(cell.text("text"), Modifier.widthIn(max = 240.dp), Size.SM, lines = 1) }
    when (val column = cell.text("id")) {
        "status" -> Box(if (pointed) Modifier.border(2.dp, C.primary, CircleShape) else Modifier) {
            Cell("status:$id", { m.menuOf(it, "status", "id" to id) }, hold = hold) { StatusBadge(cell.obj("status")) }
        }
        "priority" -> Cell("priority:$id", { m.menuOf(it, "priority", "id" to id) }, hold = hold) { PriorityLabel(cell.obj("priority")) }
        "assignee" -> Cell("people:$id", { m.menuOf(it, "people", "id" to id) }, hold = hold) { People(cell.rows("people")) }
        "due" -> Cell("due:$id", { m.pickDate(it, id, "due", cell.text("value")) }, hold = hold) {
            Txt(cell.obj("due").text("text"), color = C.tone(cell.obj("due").text("tone")), lines = 1)
        }
        "comments" -> Cell("comments:$id", { comment(cell.text("comment")) }, tr("最新のコメントを開く"), hold) {
            Line(gap = s(1)) {
                Icon("message-square", size = rem(.875f), tint = C.mutedText)
                text()
            }
        }
        "last_comment" -> Cell("last_comment:$id", { comment(cell.text("comment")) }, hold = hold, content = text)
        "estimate" -> Cell("estimate:$id", { m.pickEstimate(it, id, cell.text("value")) }, hold = hold, content = text)
        else -> Cell("$column:$id", hold, hold = hold, content = text)
    }
}

@Composable
fun Cell(tag: String, open: (Rect) -> Unit, tip: String = "", hold: ((Rect) -> Unit)? = null, content: @Composable () -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Box(
        Modifier.keep { bounds = it }.press(tag, tip, active = C.pressed, corner = Round.md, hold = hold?.let { { it(bounds) } }) { open(bounds) }.heightIn(min = rem(1.5f)).padding(horizontal = s(2), vertical = s(.5f)),
        contentAlignment = Alignment.CenterStart,
    ) { CompositionLocalProvider(LocalLeading provides 1.25f, LocalInk provides C.secondaryText) { content() } }
}

@Composable
fun People(people: List<JSONObject>) {
    if (people.isEmpty()) {
        Quiet(tr("未割り当て"), size = Size.SM, lines = 1)
        return
    }
    Wrap(gap = s(2.5f), gapY = s(1)) {
        for (person in people) Row(horizontalArrangement = Arrangement.spacedBy(s(1.5f)), verticalAlignment = Alignment.CenterVertically) {
            Avatar(person)
            Txt(person.text("name"), lines = 1)
        }
    }
}

@Composable
private fun Marks(window: Window, row: JSONObject) {
    val home = row.optJSONObject("home")
    val labels = row.strings("labels")
    val percent = row.optInt("percent")
    val linked = row.optInt("linked")
    val columns = row.rows("columns")
    if (home == null && labels.isEmpty() && percent == 0 && linked == 0 && columns.isEmpty()) return
    Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(s(1)), Alignment.CenterVertically) {
        if (home != null) Row(
            Modifier.widthIn(max = rem(16)).press("home:${row.text("id")}", corner = Round.md) { window.go(Place("list", home.text("id"))) }.padding(horizontal = s(1.5f)),
            Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
        ) {
            Icon(home.text("icon"), size = u(12), tint = tint(home.text("tint"), C.foreground))
            Quiet(home.text("name"), Modifier.weight(1f, fill = false), lines = 1)
        }
        for (label in labels) Label(label)
        if (percent > 0) Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.CenterVertically) {
            Percent(percent, u(48))
            Quiet("$percent%", lines = 1)
        }
        if (linked > 0) Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.CenterVertically) {
            Icon("link", size = rem(.75f), tint = C.mutedText)
            Quiet(tr("同期 {n}", "n" to linked), lines = 1)
        }
        for (column in columns) Quiet("${column.text("name")} ${column.text("value")}", lines = 1)
    }
}

@Composable
private fun Label(text: String) = Box(
    Modifier.clip(CircleShape).background(C.secondary).edge(1.dp, C.foreground.copy(alpha = .2f), CircleShape).padding(horizontal = s(2)),
) { Txt(text, size = Size.XS, lines = 1) }

@Composable
private fun QuickAdd(m: Mobile, window: Window, scope: String, list: JSONObject) {
    val quick = list.obj("quick")
    val key = "add:$scope"
    val text = m.drafts[key]
    val add = {
        if (text.isNotBlank()) {
            m.drafts[key] = ""
            m.act("add_task", "scope" to scope, "title" to text.trim(), "quick" to quick.obj("value")) { done ->
                window.ask(scope, json("tab" to done.text("tab"), "quick" to JSONObject()))
                m.arrange(done.text("id"), false)
            }
        }
    }
    val set = { change: JSONObject ->
        window.ask(scope, change)
        m.act("quick", "scope" to scope, "quick" to change.obj("quick"))
        Unit
    }
    Column(
        Modifier.fillMaxWidth().background(C.muted.copy(alpha = .3f)).padding(horizontal = s(3), vertical = s(2)), Arrangement.spacedBy(s(2)),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(s(2)), verticalAlignment = Alignment.CenterVertically) {
            Entry(text, { m.drafts[key] = it }, Modifier.weight(1f), tr("タスクを追加…"), tip = tr("タスクを追加"), tag = "quick-add", icon = "plus", done = add)
            Btn(tr("追加"), fill = Fill.Primary, tag = "quick-submit", enabled = text.isNotBlank(), run = add)
        }
        Wrap(gap = s(1)) {
            Cell("quick-status", { m.setMenu(it, quick.rows("statusMenu"), set) }) { StatusBadge(quick.obj("status")) }
            Cell("quick-priority", { m.setMenu(it, quick.rows("priorityMenu"), set) }) { PriorityLabel(quick.obj("priority")) }
            Cell("quick-people", { m.setMenu(it, quick.rows("peopleMenu"), set) }) { People(quick.rows("people")) }
            Cell("quick-due", { at -> m.pickDate(at, quick.text("dueValue"), json("field" to "due", "workspace" to scope.takeIf { it !in setOf("all", "unfiled") })) { due -> set(json("quick" to quick.obj("value").with("due" to due))) } }) {
                Txt(quick.obj("due").text("text"), color = C.tone(quick.obj("due").text("tone")), lines = 1)
            }
        }
    }
}
