package app.malakt.mobile

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import org.json.JSONObject

private const val WHOLE = Int.MAX_VALUE
private val BROAD = setOf("people", "date", "menu", "elapsed")

@Composable
fun TaskSheet(m: Mobile, window: Window, id: String) {
    val task = view(m, screen("task", "id" to id)) { if (window.task == id) window.task = "" } ?: return
    val scroll = rememberScrollState()
    val crew = steady(task.part("id", "title", "mentions", "tracked"))
    val timeline = task.rows("timeline")
    val tall = LocalConfiguration.current.screenHeightDp >= 1000
    var step by rememberSaveable(id) { mutableIntStateOf(0) }
    LaunchedEffect(id) {
        if (step == WHOLE) return@LaunchedEffect
        val start = withFrameNanos { it }
        val rest = if (tall) 0L else Look.span(160) * 1_000_000L
        while (withFrameNanos { it } - start < rest) continue
        step = 1
        while (step <= timeline.size) {
            withFrameNanos { }
            step += 8
        }
        withFrameNanos { }
        step = WHOLE
    }
    LaunchedEffect(id) { if (task.optBoolean("unread")) m.act("read_task", "id" to id, "all" to true) }
    LaunchedEffect(task.optBoolean("answered")) { if (task.optBoolean("answered")) m.act("read_task", "id" to id) }
    Column(Modifier.fillMaxSize().testTag("sheet")) {
        Snug {
            Row(
                Modifier.fillMaxWidth().background(glass(C.popover)).height(maxOf(s(12), TOUCH)).bottomLine().padding(start = s(4), end = s(2)),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Txt(tr("タスクの詳細"), Modifier.weight(1f).heads(), bold = true, lines = 1)
                Btn(icon = "link", size = Big.S, tip = tr("リンクをコピー"), ticks = true) { m.copy(task.text("url")) }
                Btn(icon = "bookmark", size = Big.S, tip = tr("完了チケット")) { m.tickets(id) }
                Btn(icon = "ellipsis", size = Big.S, tip = tr("メニュー"), tag = "detail-menu", place = { at ->
                    m.menuOf(at, "sheet", "id" to id, corner = Corner.TopRight, more = listOf(
                        Choice(tr("タブで出す"), "panels-top-left") {
                            val place = window.place
                            m.addWindow(place)
                            m.window.task = id
                        },
                        Choice(tr("一覧に戻す"), "list-todo") { window.task = "" },
                    ))
                }) {}
                Btn(icon = "x", size = Big.S, tip = tr("閉じる"), tag = "detail-close") { window.task = "" }
            }
        }
        Column(
            Modifier.weight(1f).clearOfKeys().fadingBar(scroll).verticalScroll(scroll).foot().padding(s(4)),
            Arrangement.spacedBy(s(4)),
        ) {
            Stack(gap = s(1.5f)) {
                TitleRow(m, task)
                Links(m, task)
            }
            Hand(m, window, task)
            Made(m, task)
            Description(m, window, steady(task.part("id", "description", "prose", "mentions", "readonly")))
            Card(gap = s(3), pad = s(4)) { for (prop in task.rows("props")) key(prop.text("name")) { Prop(m, window, crew, steady(prop)) } }
            Actions(m, task)
            val pinned = task.rows("pinned")
            if (pinned.isNotEmpty()) Stack(Modifier.fillMaxWidth().clip(RoundedCornerShape(Round.md)).background(C.secondary).padding(s(2)), s(1)) {
                Quiet(tr("ピン留め"))
                for (comment in pinned) key(comment.text("id")) { Bubble(m, window, crew, steady(comment), true) }
            }
            Reports(m, window, task, crew)
            if (step == 0) return@Column
            Comments(m, window, task, crew, if (step == WHOLE) timeline else timeline.take(step - 1), step == WHOLE)
            for (plugin in task.rows("plugins")) PluginCard(m, task, plugin)
            Subtasks(m, window, task)
            Attachments(m, task)
            if (step != WHOLE) return@Column
            Card {
                Section(tr("削除"))
                Btn(tr("このタスクを削除"), fill = Fill.DangerFramed, size = Big.S) { m.deleteTasks(listOf(id), task.rows("props").any { it.rows("linked").isNotEmpty() }) }
            }
            Spacer(Modifier.height(s(8)))
        }
    }
}

@Composable
fun Section(name: String, modifier: Modifier = Modifier) = Txt(name, modifier.heads(), Size.BASE, bold = true, lines = 1)

@Composable
private fun WhenGone(run: () -> Unit) {
    val last by rememberUpdatedState(run)
    DisposableEffect(Unit) { onDispose { last() } }
}

@Composable
private fun TitleRow(m: Mobile, task: JSONObject) {
    val id = task.text("id")
    val title = task.text("title")
    var text by remember(id) { mutableStateOf<String?>(null) }
    var begun by remember(id) { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    val fresh = m.naming == id
    LaunchedEffect(fresh) {
        if (fresh) {
            begun = title
            text = title
        }
    }
    val now = text
    if (now == null) {
        Row(
            Modifier.offset(x = -u(8)).press("detail-title", "", active = C.accent.copy(alpha = .4f), corner = Round.md) {
                begun = title
                text = title
            }.padding(1.dp).padding(horizontal = s(2), vertical = s(1)),
            Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
        ) {
            Txt(title, Modifier.weight(1f, fill = false), Size.XL, bold = true)
            if (task.optBoolean("readonly")) Icon("lock", size = u(14), tint = C.mutedText)
        }
        return
    }
    val done = {
        if (text != null) {
            text = null
            if (m.naming == id) m.naming = ""
            if (now.isNotBlank() && now.trim() != begun && now.trim() != title) m.act("title", "id" to id, "text" to now.trim())
        }
    }
    WhenGone(done)
    LaunchedEffect(Unit) { focus.requestFocus() }
    val manager = LocalFocusManager.current
    Entry(
        now, { if ('\n' in it) manager.clearFocus() else text = it }, Modifier.fillMaxWidth(), tip = tr("タイトル"), tag = "title-input",
        focus = focus, all = fresh, most = 8, size = Size.XL, bold = true, leave = done,
    )
}

@Composable
private fun Links(m: Mobile, task: JSONObject) {
    val id = task.text("id")
    var adding by remember(id) { mutableStateOf<String?>(null) }
    val focus = remember { FocusRequester() }
    Wrap(gap = s(1.5f)) {
        for (link in task.rows("urls")) {
            val url = link.text("url")
            LinkChip(link.text("icon"), link.text("label"), tr("URL を外す"), { m.copy(url) }, { m.browse(url) }) { m.act("remove_url", "id" to id, "text" to url) }
        }
        for (artifact in task.rows("artifacts")) {
            val name = artifact.text("title")
            LinkChip("panels-top-left", name, tr("アーティファクトを削除"), null, { m.go(json("go" to "artifact", "id" to artifact.text("id"))) }) {
                m.layers.confirm(tr("アーティファクトを削除"), tr("「{name}」を削除します。元に戻せません。", "name" to name), tr("削除する")) { m.act("delete_artifact", "id" to artifact.text("id")) }
            }
        }
        val text = adding
        if (text == null) Btn(icon = "link", fill = Fill.Ghost, size = Big.XS, tip = tr("URL を追加")) { adding = "" }
        else {
            val save = {
                adding = null
                if (text.isNotBlank()) m.act("add_url", "id" to id, "text" to text)
            }
            Entry(text, { adding = it }, Modifier.width(u(260)), "https://", "URL", "url-input", small = true, focus = focus, kind = KeyboardType.Uri, leave = { if (adding != null) save() }, done = save)
            LaunchedEffect(Unit) { focus.requestFocus() }
        }
    }
}

@Composable
private fun LinkChip(icon: String, label: String, tip: String, hold: (() -> Unit)?, open: () -> Unit, remove: () -> Unit) = Row(
    Modifier.widthIn(max = 400.dp).press("link:$label", active = C.accent, corner = Round.md, hold = hold, more = tr("コピー"), run = open).edge(1.dp, C.border, RoundedCornerShape(Round.md))
        .padding(start = s(2), end = s(.5f), top = s(.5f), bottom = s(.5f)),
    Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
) {
    Icon(icon, size = rem(.875f))
    Txt(label, Modifier.weight(1f, fill = false), lines = 1)
    RemoveX(tip, "unlink:$label", remove)
}

@Composable
private fun Hand(m: Mobile, window: Window, task: JSONObject) {
    val id = task.text("id")
    val state = m.handed(id)
    val kind = state.text("kind")
    val why = state.text("why")
    var open by remember(id) { mutableStateOf(false) }
    if (kind == "arrange" && state.optBoolean("busy")) Row(horizontalArrangement = Arrangement.spacedBy(s(2)), verticalAlignment = Alignment.CenterVertically) {
        Spinner(rem(.875f))
        Shimmer(tr("AI が整えています"))
    }
    if (why.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(s(2)), verticalAlignment = Alignment.CenterVertically) {
        Icon("bot", size = rem(.875f), tint = C.mutedText)
        Quiet(why, Modifier.weight(1f, fill = false), Size.SM)
        Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = if (kind == "track") tr("もう一度更新する") else tr("もう一度整える"), tag = "arrange-again") { m.hand(kind, id) }
        if (!m.mirrored) Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("閉じる"), tag = "arrange-close") { m.arranging.remove(id) }
    }
    Line(gap = s(1)) {
        Btn(icon = "bot", fill = Fill.Ghost, size = Big.XS, tip = tr("このタスクについて AI と話す")) { m.askAbout(task) }
        Btn(icon = "terminal", fill = Fill.Ghost, size = Big.XS, tip = tr("このタスクでターミナルを開く"), tag = "task-terminal") {
            window.terminal.open(id, task.text("title"))
            window.go(Place("terminal"))
        }
        val runs = task.rows("runs")
        if (runs.isNotEmpty()) Btn(tr("AI の記録 {n}", "n" to runs.size), if (open) "chevron-down" else "chevron-right", fill = Fill.Ghost, size = Big.XS, tag = "ai-log") { open = !open }
    }
    Unfold(open) { Column(Modifier.fillMaxWidth()) { for (run in task.rows("runs")) key(run.text("id")) { Run(m, run, false) } } }
}

@Composable
private fun Made(m: Mobile, task: JSONObject) {
    val id = task.text("id")
    Wrap(gap = s(3), gapY = s(3)) {
        StatusBadge(task.obj("status"))
        Btn(tr("変更履歴"), "rotate-ccw-clock", size = Big.S) { m.history(id) }
        Quiet(task.obj("workspace").text("name"), size = Size.SM, lines = 1)
        if (!task.isNull("synced")) Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.CenterVertically) {
            Icon("refresh-cw", size = rem(.75f), tint = C.mutedText)
            Quiet(task.text("synced"), size = Size.SM, lines = 1)
        }
        Wrap(gap = s(3), gapY = s(1)) {
            for (made in task.rows("made")) Line(gap = s(1.5f)) {
                made.optJSONObject("who")?.let { who ->
                    Ink(C.mutedText) { Speaker(who, if (who.isNull("initial")) u(24) else s(6)) }
                    Txt(who.text("name"), bold = true, lines = 1)
                    if (!who.isNull("badge")) Badge(who.text("badge"))
                }
                Quiet(made.text("text"), size = Size.SM)
            }
        }
    }
}

class Badged(val icon: String, val name: String, val tint: String) {
    companion object {
        fun of(row: JSONObject) = row.text("mark").takeIf { it.isNotEmpty() }?.let { Badged(it, row.text("badge"), row.text("tint")) }
    }
}

@Composable
fun roomy() = LocalConfiguration.current.screenWidthDp >= 448

@Composable
fun Mark(mark: Badged, named: Boolean = true) = Line(
    Modifier.clearAndSetSemantics { contentDescription = mark.name }.clip(RoundedCornerShape(rem(.25f))).background(tint(mark.tint, C.mutedText))
        .padding(horizontal = s(if (named) 1f else .5f), vertical = s(.5f)),
    s(1),
) {
    Icon(mark.icon, size = rem(.75f), tint = Color.White)
    if (named) Txt(mark.name, size = Size.XS, color = Color.White, lines = 1, leading = 1f)
}

@Composable
fun Badge(text: String) = Box(Modifier.clip(CircleShape).background(C.secondary).edge(1.dp, C.border, CircleShape).padding(horizontal = s(1.5f))) { Quiet(text, lines = 1) }

@Composable
private fun Prop(m: Mobile, window: Window, task: JSONObject, prop: JSONObject) {
    val id = task.text("id")
    val kind = prop.text("kind")
    val menu = { at: Rect -> m.menuOf(at, prop.obj("menu").text("of"), "id" to id); Unit }
    val value: @Composable (Modifier) -> Unit = { place ->
        Box(place) {
            when (kind) {
                "status" -> Cell("p-status", menu) { StatusBadge(prop.obj("status")) }
                "priority" -> Cell("p-priority", menu) { PriorityLabel(prop.obj("priority")) }
                "people" -> Assignees(m, id, prop)
                "date" -> Cell("p-${prop.text("id")}", { m.pickDate(it, id, prop.text("id"), prop.text("value")) }) {
                    if (prop.isNull("text")) Quiet(tr("未設定"), size = Size.SM) else Txt(prop.text("text"))
                }
                "menu" -> Stack(gap = s(1)) {
                    Select(prop.text("text"), Modifier.spill(s(3)), "p-${prop.text("id")}", prop.text("name"), prop.text("icon"), true, open = menu)
                    if (!prop.isNull("note")) Quiet(prop.text("note"))
                }
                "words" -> Line(gap = s(1)) {
                    Box(Modifier.weight(1f, fill = false)) { Inline(prop.text("text"), tr("未設定"), "p-${prop.text("id")}") { m.act("repeat_ai", "id" to id, "text" to it) } }
                    if (prop.text("text").isNotEmpty()) RemoveX(tr("AI への指示を外す"), "p-${prop.text("id")}-remove") { m.act("repeat_ai", "id" to id, "text" to "") }
                }
                "percent" -> Wrap(gap = s(1.5f)) {
                    val value = prop.optInt("value")
                    Line(Modifier.padding(end = s(1))) {
                        Percent(value, u(64))
                        Txt("$value%", lines = 1)
                    }
                    val choices = prop.getJSONArray("choices")
                    for (at in 0 until choices.length()) Chip("${choices.getInt(at)}%", choices.getInt(at) == value, tag = "p-percent:${choices.getInt(at)}") { m.act("percent", "id" to id, "value" to choices.getInt(at)) }
                    val state = m.handed(id)
                    val tracked = if (m.mirrored) state.text("tracked") else task.text("tracked")
                    if (state.optBoolean("busy") && state.text("kind") == "track") Line {
                        Spinner(rem(.875f))
                        Shimmer(tr("AI がコメントから更新中"))
                    }
                    else if (tracked.isNotEmpty()) Btn(icon = "undo-2", fill = Fill.Ghost, size = Big.S, tip = tr("AI の更新（{what}）を元に戻す", "what" to tracked), tag = "tracked-undo") {
                        val question = tr("「{name}」の AI の更新（{tracked}）を元に戻しますか？", "name" to task.text("title"), "tracked" to tracked)
                        m.layers.confirm(tr("元に戻す"), question, tr("元に戻す")) { m.hand("undo", id) }
                    }
                }
                "estimate" -> Cell("p-estimate", { m.pickEstimate(it, id, prop.text("text")) }) {
                    if (prop.isNull("text")) Quiet(tr("未設定"), size = Size.SM) else Txt(prop.text("text"))
                }
                "elapsed" -> Elapsed(prop, menu)
                "labels" -> Labels(m, id, prop.strings("labels"))
                "parent" -> Parent(m, window, id, prop.optJSONObject("parent"))
                "places" -> Places(m, id, prop)
                else -> Txt(prop.text("text"), Modifier.padding(top = s(1)))
            }
        }
    }
    val name = prop.text("name")
    if (kind in BROAD && LocalConfiguration.current.screenWidthDp.dp - s(16) - u(96) < rem(9)) Stack(Modifier.fillMaxWidth(), s(1)) {
        Txt(name, color = C.mutedText, bold = true)
        value(Modifier.fillMaxWidth())
    } else Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2))) {
        Txt(name, Modifier.width(u(96)).alignByBaseline().padding(top = s(1)), color = C.mutedText, bold = true)
        value(Modifier.weight(1f).alignByBaseline())
    }
}

@Composable
fun Inline(text: String, empty: String, tag: String, save: (String) -> Unit) {
    var now by remember(tag) { mutableStateOf<String?>(null) }
    val focus = remember { FocusRequester() }
    val open = now
    if (open == null) {
        Box(Modifier.press(tag, active = C.accent.copy(alpha = .4f), corner = Round.md) { now = text }.heightIn(min = 32.dp).padding(horizontal = s(2)), contentAlignment = Alignment.CenterStart) {
            if (text.isEmpty()) Quiet(empty, size = Size.SM) else Txt(text)
        }
        return
    }
    val done = {
        if (now != null) {
            now = null
            if (open != text) save(open)
        }
    }
    WhenGone(done)
    Entry(open, { now = it }, Modifier.fillMaxWidth(), tag = "$tag-input", tip = empty, focus = focus, most = 8, leave = done)
    LaunchedEffect(Unit) { focus.requestFocus() }
}

@Composable
private fun Assignees(m: Mobile, id: String, prop: JSONObject) {
    var open by remember(id) { mutableStateOf(false) }
    val people = prop.rows("people")
    Stack(gap = 0.dp) {
        Column(
            Modifier.fillMaxWidth().bleed(u(8)).folds(open).press("p-people", base = if (open) C.accent.copy(alpha = .4f) else Color.Transparent, active = C.accent.copy(alpha = .4f), corner = Round.md) { open = !open }
                .padding(horizontal = s(2), vertical = s(1)),
            Arrangement.spacedBy(s(1.5f)),
        ) {
            if (people.isEmpty()) Quiet(tr("未割り当て"), size = Size.SM)
            for (person in people) Row(horizontalArrangement = Arrangement.spacedBy(s(2)), verticalAlignment = Alignment.CenterVertically) {
                val name = person.text("name")
                val done = person.optBoolean("done")
                Dot(done, if (done) tr("{name} さんの分を未完了に戻す", "name" to name) else tr("{name} さんの分を完了にする", "name" to name), "p-done:$name") { m.act("share", "id" to id, "person" to person.text("id")) }
                Avatar(person)
                Txt(name, Modifier.weight(1f, fill = false), lines = 1)
                if (person.has("roles")) Box(
                    Modifier.clip(RoundedCornerShape(4.dp)).background(C.muted).edge(1.dp, C.border, RoundedCornerShape(4.dp)).padding(horizontal = s(1.5f), vertical = s(.5f)),
                ) { Txt(person.text("roles"), size = Size.XS, color = C.mutedText, bold = true, lines = 1) }
            }
        }
        Unfold(open) {
            Stack(Modifier.fillMaxWidth().padding(top = s(1)), s(1)) {
                Column(Modifier.fillMaxWidth().panel(C.background, C.border, Round.md)) {
                    prop.rows("choices").forEachIndexed { at, person ->
                        val key = person.text("id")
                        val on = person.optBoolean("on")
                        Column(if (at > 0) Modifier.topLine() else Modifier) {
                            Row(
                                Modifier.fillMaxWidth().press("p-as:${person.text("name")}", active = C.accent) { m.act("person", "id" to id, "person" to key) }.padding(horizontal = s(3), vertical = s(2)),
                                Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
                            ) {
                                Tick(on, s(5))
                                Avatar(person)
                                Name(m, key, person.text("name"), Modifier.weight(1f)) { m.act("rename_person", "id" to key, "text" to it) }
                            }
                            if (person.has("roles")) Wrap(Modifier.padding(start = s(10), end = s(3), top = s(.5f), bottom = s(2)), s(1.5f)) {
                                for (role in person.rows("roles")) {
                                    val lit = role.optBoolean("on")
                                    val color = if (lit) C.primaryText else ink()
                                    Row(
                                        Modifier.press("p-role:${person.text("name")}:${role.text("code")}", base = if (lit) C.primary else C.background, active = if (lit) C.primaryPressed else C.accent, corner = Round.md) {
                                            m.act("role", "id" to id, "person" to key, "role" to role.text("code"))
                                        }.edge(1.dp, if (lit) C.primary else C.border, RoundedCornerShape(Round.md)).padding(horizontal = s(2), vertical = s(1)),
                                        Arrangement.spacedBy(s(1)), Alignment.CenterVertically,
                                    ) {
                                        Txt(role.text("code"), size = Size.XS, color = color, bold = true)
                                        Txt(role.text("label"), size = Size.XS, color = color, lines = 1)
                                    }
                                }
                            }
                        }
                    }
                }
                Btn(tr("担当者を登録"), "user-plus", fill = Fill.Ghost, size = Big.S, place = { m.menuOf(it, "other_people", "id" to id) }) {}
            }
        }
    }
}

@Composable
private fun Elapsed(prop: JSONObject, menu: (Rect) -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Stack(gap = s(1)) {
        Row(
            Modifier.keep { bounds = it }.press("p-elapsed", active = C.pressed, corner = Round.md) { menu(bounds) }.heightIn(min = rem(1.5f)).padding(horizontal = s(2), vertical = s(.5f)),
            Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
        ) {
            CompositionLocalProvider(LocalLeading provides 1.25f, LocalInk provides C.secondaryText) { Wrap(Modifier.weight(1f, fill = false), s(2), 0.dp) {
                if (prop.optBoolean("running")) Icon("timer", size = rem(.875f), tint = C.mutedText)
                Txt(prop.text("text"), color = if (prop.optBoolean("over")) C.danger else ink(), lines = 1)
                prop.optJSONObject("diff")?.let { diff ->
                    val over = diff.optBoolean("over")
                    Box(Modifier.clip(RoundedCornerShape(Round.md)).background(if (over) C.danger.copy(alpha = .12f) else C.secondary).padding(horizontal = s(1.5f))) {
                        Txt(diff.text("text"), size = Size.XS, color = if (over) C.danger else C.mutedText, lines = 1)
                    }
                }
                if (prop.has("span")) Quiet(prop.text("span"))
            } }
            Icon("chevron-down", size = rem(.875f), tint = C.mutedText)
        }
        prop.optJSONObject("meter")?.let { meter ->
            val spent = meter.optDouble("spent")
            val estimate = meter.optDouble("estimate").coerceAtLeast(1.0)
            val whole = maxOf(spent, estimate)
            Row(Modifier.padding(horizontal = s(2)).widthIn(max = u(260)).fillMaxWidth().height(u(6)).clip(CircleShape).background(C.muted)) {
                val within = (minOf(spent, estimate) / whole).toFloat()
                val over = ((spent - estimate).coerceAtLeast(0.0) / whole).toFloat()
                if (within > 0f) Box(Modifier.weight(within).fillMaxHeight().background(C.success))
                if (over > 0f) Box(Modifier.weight(over).fillMaxHeight().background(C.danger))
                if (1f - within - over > .001f) Spacer(Modifier.weight(1f - within - over))
            }
        }
        if (!prop.isNull("pr")) Quiet(prop.text("pr"), Modifier.padding(horizontal = s(2)))
    }
}

@Composable
private fun Labels(m: Mobile, id: String, labels: List<String>) {
    var text by remember(id) { mutableStateOf("") }
    Wrap(gap = s(1.5f)) {
        for (label in labels) Line(Modifier.clip(CircleShape).background(C.secondary).padding(start = s(2.5f), end = s(.5f), top = s(.5f), bottom = s(.5f)), s(.5f)) {
            Txt(label, Modifier.weight(1f, fill = false), color = C.secondaryText, lines = 1)
            RemoveX(tr("「{name}」を外す", "name" to label), "unlabel:$label") { m.act("remove_label", "id" to id, "text" to label) }
        }
        Entry(text, { text = it }, Modifier.width(u(168)), tr("ラベルを追加"), tag = "label-input", small = true) {
            if (text.isNotBlank()) {
                m.act("add_label", "id" to id, "text" to text.trim())
                text = ""
            }
        }
    }
}

@Composable
private fun Parent(m: Mobile, window: Window, id: String, parent: JSONObject?) {
    if (parent == null) {
        Quiet(tr("なし"), size = Size.SM)
        return
    }
    Line {
        Txt(parent.text("title"), Modifier.weight(1f, fill = false), lines = 1)
        Btn(tr("開く"), size = Big.XS, tag = "parent-open") { window.task = parent.text("id") }
        Btn(tr("外す"), fill = Fill.Ghost, size = Big.XS, tag = "parent-drop") { m.act("parent", "id" to id, "parent" to null) }
    }
}

@Composable
private fun Places(m: Mobile, id: String, prop: JSONObject) = Stack(gap = s(1)) {
    Line {
        Txt(prop.obj("home").text("name"), Modifier.weight(1f, fill = false).alignByBaseline(), lines = 1)
        Btn(tr("移動"), modifier = Modifier.alignByBaseline(), size = Big.XS, tag = "move") { m.moveTasks(listOf(id)) }
    }
    for (place in prop.rows("linked")) Line {
        Txt(place.text("name"), Modifier.weight(1f, fill = false).alignByBaseline(), lines = 1)
        Btn(tr("外す"), modifier = Modifier.alignByBaseline(), fill = Fill.Ghost, size = Big.XS, tag = "unlink:${place.text("name")}") { m.act("unlink", "id" to id, "workspace" to place.text("id")) }
    }
    if (prop.optBoolean("linkable")) Btn(tr("ほかのワークスペースと同期"), fill = Fill.Ghost, size = Big.XS) { m.linkTask(id) }
}

@Composable
fun StateBtn(name: String, look: JSONObject, size: Big = Big.M, enabled: Boolean = true, run: () -> Unit) =
    Btn(name, look.text("icon"), fill = if (look.text("id") == "completed") Fill.Success else Fill.Framed, size = size, enabled = enabled, run = run)

@Composable
private fun Actions(m: Mobile, task: JSONObject) = Stack {
    val id = task.text("id")
    Wrap {
        for (action in task.rows("actions")) StateBtn(action.text("name"), action.obj("look")) { m.act(action.obj("act")) { m.arrange(id, true) } }
    }
    if (!task.isNull("note")) Quiet(task.text("note"))
}

@Composable
private fun Reports(m: Mobile, window: Window, task: JSONObject, crew: JSONObject) {
    val reports = task.rows("reports")
    if (reports.isEmpty() && !task.optBoolean("reportEmpty")) return
    Stack(Modifier.fillMaxWidth().edge(1.dp, C.border, RoundedCornerShape(Round.md)).padding(s(2)), s(1)) {
        Quiet(tr("完了報告"))
        for (report in reports) key(report.text("id")) { Bubble(m, window, crew, steady(report), true) }
        if (reports.isEmpty()) {
            Txt(tr("完了報告はまだありません"))
            Btn(tr("完了報告を書く"), "pen", size = Big.S) { window.compose(task.text("id"), Compose("report")) }
        }
    }
}

@Composable
private fun Description(m: Mobile, window: Window, task: JSONObject) {
    val id = task.text("id")
    val key = "description:$id"
    var open by remember(id) { mutableStateOf(m.drafts.peek(key).isNotEmpty()) }
    val focus = remember { FocusRequester() }
    Card {
        Section(tr("説明"))
        val time = Look.span(200)
        AnimatedContent(open, Modifier.fillMaxWidth(), {
            fadeIn(tween(time)) togetherWith fadeOut(snap()) using SizeTransform(clip = false) { _, _ -> tween(time, easing = Quint) }
        }, label = "description") { writing ->
            if (writing) Stack { Writing(m, task, key, focus) { open = false } } else Written(m, window, task) { open = true }
        }
    }
}

@Composable
private fun Writing(m: Mobile, task: JSONObject, key: String, focus: FocusRequester, leave: () -> Unit) {
    val id = task.text("id")
    val close = {
        m.drafts[key] = ""
        leave()
    }
    Composer(m, key, task.rows("mentions"), id, tr("説明を追加…"), focus, task.text("description"), 8)
    LaunchedEffect(Unit) { focus.requestFocus() }
    Row(horizontalArrangement = Arrangement.spacedBy(s(2))) {
        Btn(tr("保存"), fill = Fill.Primary, size = Big.S, tag = "description-save") {
            val text = m.drafts[key].ifEmpty { task.text("description") }
            m.act("description", "id" to id, "text" to text) { close() }
        }
        Btn(tr("キャンセル"), size = Big.S, tag = "description-cancel", run = close)
    }
}

@Composable
private fun Written(m: Mobile, window: Window, task: JSONObject, edit: () -> Unit) {
    val id = task.text("id")
    if (task.text("description").isBlank()) {
        Box(Modifier.fillMaxWidth().press("description", active = C.accent.copy(alpha = .4f), corner = Round.md, run = edit).padding(vertical = s(1))) { Quiet(tr("説明を追加…"), size = Size.SM) }
        return
    }
    val picked = remember(id) { Picked() }
    Stack {
        picked.Around { Prose(m, task.rows("prose"), Modifier.fillMaxWidth()) }
        Row(horizontalArrangement = Arrangement.spacedBy(s(1))) {
            Btn(tr("編集"), fill = Fill.Ghost, size = Big.XS, tag = "description", run = edit)
            if (!task.optBoolean("readonly")) Btn(tr("選択範囲にコメント"), fill = Fill.Ghost, size = Big.XS, tag = "description-quote") {
                val quote = picked.text()
                if (quote.isEmpty()) m.fail(tr("説明の文章を選択してください。")) else window.compose(id, Compose(quote = quote))
            }
        }
    }
}

@Composable
private fun PluginCard(m: Mobile, task: JSONObject, plugin: JSONObject) = Card {
    Row(horizontalArrangement = Arrangement.spacedBy(s(2)), verticalAlignment = Alignment.CenterVertically) {
        Icon("puzzle", size = rem(.875f), tint = C.mutedText)
        Section(plugin.text("name"))
    }
    PluginFields(m, task.text("id"), plugin)
}

@Composable
private fun Subtasks(m: Mobile, window: Window, task: JSONObject) {
    val list = task.obj("subtasks")
    Card {
        Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.CenterVertically) {
            Section(tr("サブタスク"))
            Quiet(list.text("text"), lines = 1)
        }
        for (sub in list.rows("rows")) Row(
            Modifier.fillMaxWidth().press("subtask:${sub.text("id")}", corner = Round.md) { window.task = sub.text("id") }.padding(vertical = s(.5f)),
            Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
        ) {
            StatusBadge(sub.obj("status"))
            val closed = sub.optBoolean("closed")
            Txt(sub.text("title"), Modifier.weight(1f), color = if (closed) C.mutedText else ink(), strike = closed, lines = 1)
        }
        SubtaskEntry(m, task.text("id"))
    }
}

@Composable
private fun SubtaskEntry(m: Mobile, id: String) {
    val key = "subtask:$id"
    val text = m.drafts[key]
    Entry(text, { m.drafts[key] = it }, Modifier.fillMaxWidth(), tr("サブタスクを追加…"), tag = "subtask-input", small = true) {
        if (text.isNotBlank()) {
            m.drafts[key] = ""
            m.act("subtask", "id" to id, "text" to text.trim())
        }
    }
}

@Composable
private fun Attachments(m: Mobile, task: JSONObject) {
    val id = task.text("id")
    var saving by remember { mutableStateOf("") }
    val pick = rememberLauncherForActivityResult(OpenMultipleDocuments()) { if (it.isNotEmpty()) m.attach(it, id) }
    val save = rememberLauncherForActivityResult(CreateDocument("application/octet-stream")) { if (it != null) m.export(it, native("copy_file", "id" to saving)) }
    Card {
        Ends(s(2), { across ->
            Line(across) {
                Section(tr("添付"))
                Quiet(task.text("filesText"), Modifier.weight(1f), lines = 1)
            }
        }) { Btn(tr("ファイルを追加"), size = Big.S) { pick.launch(arrayOf("*/*")) } }
        for (file in task.rows("files")) {
            val name = file.text("name")
            val key = file.text("id")
            if (file.optBoolean("image")) Picture(m, json("file" to key, "alt" to name))
            Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.CenterVertically) {
                Txt(name, Modifier.weight(1f), lines = 1)
                Quiet(file.text("size"), lines = 1)
                Btn(tr("開く"), fill = Fill.Ghost, size = Big.XS, tag = "file-open:$name") { m.openFile(key, name) }
                Btn(tr("保存"), fill = Fill.Ghost, size = Big.XS, tag = "file-save:$name") {
                    saving = key
                    save.launch(name)
                }
                Btn(tr("削除"), fill = Fill.Ghost, size = Big.XS, tag = "file-delete:$name") { m.detach(key, id) }
            }
        }
    }
}
