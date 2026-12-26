package app.malakt.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import org.json.JSONObject

data class Compose(val mode: String = "comment", val thread: String = "", val quote: String = "") {
    fun key(task: String) = if (mode == "reply") "reply:$thread" else "$mode:$task"
}

@Composable
fun Comments(m: Mobile, window: Window, task: JSONObject, crew: JSONObject, timeline: List<JSONObject>, whole: Boolean) {
    val id = task.text("id")
    Card(Modifier.testTag("comments")) {
        Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.CenterVertically) {
            Section(tr("コメント"))
            Quiet(task.text("commentsText"), lines = 1)
        }
        for (row in timeline) when (row.text("kind")) {
            "event" -> EventRow(m, id, steady(row))
            "thread" -> key(row.text("id")) { ThreadBox(m, window, crew, steady(row)) }
            else -> key(row.text("id")) { Bubble(m, window, crew, steady(row)) }
        }
        if (whole) for (bot in m.answering(id)) Row(horizontalArrangement = Arrangement.spacedBy(s(2))) {
            Face(bot.with("main" to false), u(24), busy = true)
            Stack(gap = s(1)) {
                Line(gap = s(1)) {
                    Txt(bot.text("name"), lines = 1)
                    if (bot.optBoolean("main")) MainStar()
                }
                Box(Modifier.clip(RoundedCornerShape(u(4), u(14), u(14), u(14))).background(C.foreground.copy(alpha = .08f)).padding(horizontal = s(3), vertical = s(2))) { Shimmer(tr("答えを書いています")) }
            }
        }
        if (whole && m.edits) ComposeBox(m, window, crew, steady(task.obj("compose")))
    }
}

@Composable
private fun EventRow(m: Mobile, id: String, row: JSONObject) = Row(horizontalArrangement = Arrangement.spacedBy(s(2))) {
    Box(Modifier.size(s(6)).clip(CircleShape).background(C.muted).border(1.dp, C.border, CircleShape), contentAlignment = Alignment.Center) {
        Icon(row.text("icon"), size = rem(.75f), tint = C.mutedText)
    }
    val who = row.optJSONObject("who")
    Wrap(Modifier.weight(1f), s(1.5f), 0.dp) {
        if (who != null && who.optBoolean("main")) {
            Txt(who.text("name"), bold = true, lines = 1)
            MainStar()
        }
        val lead = when {
            who == null -> ""
            who.optBoolean("main") -> tr("が{text}", "text" to "")
            row.optBoolean("san") -> tr("{name} さんが{text}", "name" to who.text("name"), "text" to "")
            else -> tr("{name}が{text}", "name" to who.text("name"), "text" to "")
        }
        androidx.compose.foundation.text.BasicText(
            buildAnnotatedString {
                withStyle(SpanStyle(C.foreground, fontWeight = FontWeight.Bold)) { append(lead) }
                append(row.text("text"))
            },
            style = style(Size.SM, C.mutedText),
        )
        if (who != null && !who.isNull("badge")) Badge(who.text("badge"))
        Quiet(row.text("time"), lines = 1)
        if (row.optBoolean("history")) Btn(tr("変更履歴"), fill = Fill.Ghost, size = Big.XS) { m.history(id) }
    }
}

@Composable
private fun ThreadBox(m: Mobile, window: Window, task: JSONObject, row: JSONObject) {
    val resolved = row.optBoolean("resolved")
    val id = row.text("id")
    var open by remember(id, resolved) { mutableStateOf(!resolved) }
    val sought = window.comment.isNotEmpty() && (listOf(row.obj("comment")) + row.rows("replies")).any { it.text("id") == window.comment }
    LaunchedEffect(sought, window.comment) { if (sought) open = true }
    Stack(Modifier.fillMaxWidth().edge(1.dp, C.border, RoundedCornerShape(Round.md)).padding(s(2)), 0.dp) {
        Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.CenterVertically) {
            Quiet((if (resolved) tr("レビュー（解決済み）") else tr("レビュー", "comment")) + if (open) "" else "　" + row.text("first"), Modifier.weight(1f), lines = 1)
            if (resolved) Btn(if (open) tr("折りたたむ") else tr("開く"), fill = Fill.Ghost, size = Big.XS, tag = "thread-fold:$id") { open = !open }
            Btn(if (resolved) tr("再開する") else tr("解決済みにする"), fill = Fill.Ghost, size = Big.XS, tag = "resolve:$id") { m.act("resolve_comment", "id" to id, "on" to !resolved) }
        }
        Unfold(open) {
            Stack(Modifier.fillMaxWidth().padding(top = s(1)), s(1)) {
                row.optJSONObject("anchor")?.let { anchor ->
                    Column(Modifier.leftLine(2.dp).padding(start = s(2))) {
                        Quiet(anchor.text("text"), size = Size.SM)
                        if (!anchor.optBoolean("found")) Quiet(tr("（説明のこの部分は書き換えられました）"))
                    }
                }
                Bubble(m, window, task, steady(row.obj("comment")))
                val replies = row.rows("replies")
                if (replies.isNotEmpty()) Stack(Modifier.padding(start = s(4)), s(1)) { for (reply in replies) key(reply.text("id")) { Bubble(m, window, task, steady(reply)) } }
                Btn(tr("返信"), fill = Fill.Ghost, size = Big.XS, tag = "reply:$id") { window.compose(task.text("id"), Compose("reply", id)) }
            }
        }
    }
}

@Composable
fun Bubble(m: Mobile, window: Window, task: JSONObject, row: JSONObject, wide: Boolean = false) {
    val id = row.text("id")
    val mine = row.optBoolean("mine")
    val grouped = row.optBoolean("grouped")
    val who = row.obj("who")
    val bring = remember { BringIntoViewRequester() }
    val lit = window.comment == id && !wide
    val edit = "edit:$id"
    var editing by remember(id) { mutableStateOf(m.drafts.peek(edit).isNotEmpty()) }
    var bounds by remember { mutableStateOf(Rect.Zero) }
    LaunchedEffect(lit) { if (lit) bring.bringIntoView() }
    val tools = {
        m.layers.popup(bounds, Corner.Free) { layer ->
            Row(Modifier.rise(Rise.Mid, 8.dp).panel(C.popover, C.border, 8.dp).padding(s(.5f)), Arrangement.spacedBy(s(.5f))) {
                val tool: @Composable (String, String, () -> Unit) -> Unit = { icon, tip, run ->
                    Btn(icon = icon, fill = Fill.Ghost, tip = tip) {
                        m.layers.close(layer)
                        run()
                    }
                }
                tool("link", tr("リンク")) { m.copy(row.text("url"), tr("リンクをコピーしました。")) }
                tool("copy", tr("コピー")) { m.copy(row.text("body"), tr("コピーしました。")) }
                tool("pen", tr("編集")) { editing = true }
                if (!row.optBoolean("report")) {
                    val pinned = row.optBoolean("pinned")
                    tool(if (pinned) "pin-off" else "pin", if (pinned) tr("ピン留めを外す") else tr("ピン留め")) { m.act("pin_comment", "id" to id, "on" to !pinned) }
                }
                tool("trash", tr("削除")) { m.act("delete_comment", "id" to id) }
            }
        }
    }
    val face: @Composable () -> Unit = { Box(Modifier.size(u(24))) { if (!grouped) Speaker(who.with("main" to false), u(24)) } }
    Row(
        Modifier.fillMaxWidth().then(if (grouped) Modifier.offset(y = (-4).dp) else Modifier).bringIntoViewRequester(bring).testTag("comment:$id"),
        Arrangement.spacedBy(s(2)),
    ) {
        if (!mine) face()
        Column(Modifier.weight(1f), Arrangement.spacedBy(s(1)), if (mine) Alignment.End else Alignment.Start) {
            val head: @Composable (Modifier) -> Unit = { across ->
                if (!mine) {
                    Txt(who.text("name"), across, lines = 1)
                    if (who.optBoolean("main")) MainStar()
                }
                if (!who.isNull("badge")) Badge(who.text("badge"))
                Quiet(if (row.optBoolean("edited")) tr("{time}（編集済み）", "time" to row.text("time")) else row.text("time"), lines = 1)
            }
            if (!grouped && Look.big) Wrap(gapY = 0.dp) { head(Modifier) }
            else if (!grouped) Line { head(Modifier.weight(1f, fill = false)) }
            if (editing) {
                val close = {
                    m.drafts[edit] = ""
                    editing = false
                }
                Composer(m, edit, task.rows("mentions"), task.text("id"), start = row.text("body"), lines = 3) {
                    Btn(tr("保存"), fill = Fill.Primary, size = Big.XS, tag = "edit-save") {
                        val text = m.drafts[edit]
                        if (text.isEmpty() || text == row.text("body")) close() else m.act("edit_comment", "id" to id, "text" to text) { close() }
                    }
                    Btn(tr("キャンセル"), size = Big.XS, tag = "edit-cancel", run = close)
                }
            } else {
                val round = u(14)
                val sharp = u(4)
                val shape = RoundedCornerShape(if (mine) round else sharp, if (mine) sharp else round, round, round)
                if (row.getJSONArray("prose").length() > 0) Box(
                    Modifier.keep { bounds = it }.clip(shape).background(if (mine) C.accent else C.foreground.copy(alpha = .08f))
                        .edge(1.dp, if (lit) C.primary else Color.Transparent, shape)
                        .tap(tag = "bubble:$id", hold = tools, run = tools).padding(horizontal = s(3), vertical = s(2)),
                ) { Prose(m, row.rows("prose"), wide = false) }
                for (card in row.rows("cards")) TaskCard(window, card)
                row.optJSONObject("agent")?.let { Continue(m, window, it, Big.S) }
            }
        }
        if (mine) face()
    }
}

@Composable
fun TaskCard(window: Window, card: JSONObject) = Row(
    Modifier.press("card:${card.text("id")}", enabled = card.has("id"), base = C.popover, corner = Round.md) { window.task = card.text("id") }
        .edge(1.dp, C.border, RoundedCornerShape(Round.md)).padding(horizontal = s(2), vertical = s(1.5f)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    if (!card.has("id")) {
        Icon("link", size = rem(.875f), tint = C.mutedText)
        Quiet(card.text("title"), size = Size.SM)
        return@Row
    }
    StatusBadge(card.obj("status"))
    Txt(card.text("title"), Modifier.weight(1f, fill = false), bold = true, lines = 1)
    Quiet(card.text("workspace"), Modifier.widthIn(max = u(90)), lines = 1)
    Icon("arrow-right", size = rem(.875f), tint = C.mutedText)
}

@Composable
private fun ComposeBox(m: Mobile, window: Window, task: JSONObject, compose: JSONObject) {
    val id = task.text("id")
    val mode = window.composing(id)
    val key = mode.key(id)
    val focus = remember { FocusRequester() }
    val bring = remember { BringIntoViewRequester() }
    LaunchedEffect(mode, window.focused) {
        if (window.focused == id) {
            bring.bringIntoView()
            focus.requestFocus()
            window.focused = ""
        }
    }
    val blank by remember(key) { derivedStateOf { m.drafts[key].isBlank() } }
    val send = { review: Boolean, status: String? ->
        m.act(
            "comment", "id" to id, "body" to m.drafts[key], "review" to review, "reply" to mode.thread.ifEmpty { null }, "status" to status, "quote" to mode.quote.ifEmpty { null },
        ) { done ->
            m.drafts[key] = ""
            window.compose(id, Compose(), false)
            m.said(id, done)
        }
        Unit
    }
    val report = mode.mode == "report"
    val quoting = mode.quote.isNotEmpty()
    val plain = mode.mode == "comment" && !quoting
    val frame = if (report) Modifier.clip(RoundedCornerShape(Round.md)).background(C.success.copy(alpha = .05f)).edge(2.dp, C.success.copy(alpha = .6f), RoundedCornerShape(Round.md)).padding(s(2)) else Modifier
    Stack(Modifier.fillMaxWidth().bringIntoViewRequester(bring).testTag("compose")) {
        if (!plain) Line {
            Quiet(if (quoting) tr("「{quote}」にレビューコメントを付けます", "quote" to mode.quote) else if (report) tr("完了報告を書く") else tr("スレッドに返信します"), Modifier.weight(1f), lines = 1)
            Btn(tr("キャンセル"), fill = Fill.Ghost, size = Big.XS, tag = "compose-cancel") { window.compose(id, Compose(), false) }
        }
        Box(Modifier.fillMaxWidth().then(frame)) { Composer(m, key, task.rows("mentions"), id, tr("コメントを追加"), focus, lines = 5) }
        if (plain) for (note in compose.strings("notes")) Quiet(note)
        Wrap {
            if (!report) Btn(if (mode.mode == "reply") tr("返信する") else tr("コメントする"), fill = Fill.Primary, size = Big.S, tag = "comment-send", enabled = !blank) { send(false, null) }
            if (plain) Btn(tr("レビューとしてコメント"), size = Big.S, enabled = !blank) { send(true, null) }
            for (action in compose.obj(if (quoting) "reply" else mode.mode).rows(if (blank) "empty" else "text")) StateBtn(action.text("name"), action.obj("look"), Big.S, !report || !blank) { send(false, action.obj("look").text("id")) }
        }
    }
}
