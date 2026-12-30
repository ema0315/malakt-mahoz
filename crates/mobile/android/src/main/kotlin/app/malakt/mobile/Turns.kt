package app.malakt.mobile

import android.media.MediaPlayer
import androidx.compose.ui.unit.Dp
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

private val PICTURE get() = u(160)

private val LINK = Regex("https?://[!#-;=?-\\[\\]-_a-~]+", RegexOption.IGNORE_CASE)

private fun trimmedLink(found: String): String {
    var link = found
    while (link.isNotEmpty()) {
        val last = link.last()
        val unbalanced = last == ')' && link.count { it == '(' } < link.count { it == ')' }
        if (last !in ".,:;!?'*_~" && !unbalanced) break
        link = link.dropLast(1)
    }
    return link
}

fun stepText(text: String, detail: String) = if (detail.isEmpty()) text else "$text\n$detail"

@Composable
fun stepMenu(at: () -> Rect, text: String, linkFrom: String = text): () -> Unit {
    val layers = LocalLayers.current
    val clipboard = LocalClipboardManager.current
    val opener = LocalUriHandler.current
    return {
        val url = LINK.find(linkFrom)?.value?.let(::trimmedLink)
        layers.menu(at(), listOfNotNull(
            Choice(tr("コピー"), "copy") { clipboard.setText(AnnotatedString(text)) },
            url?.let { Choice(tr("ブラウザで開く"), "external-link") { runCatching { opener.openUri(it) } } },
            url?.let { Choice(tr("リンクをコピー"), "link") { clipboard.setText(AnnotatedString(it)) } },
        ), Corner.Free)
    }
}

@Composable
fun StepLine(text: String, state: String, detail: String, holds: Boolean = true) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val menu = stepMenu({ bounds }, stepText(text, detail))
    Step(if (holds) Modifier.keep { bounds = it }.tap(tag = "step", hold = menu) {} else Modifier, text, state, detail)
}

@Composable
private fun Step(modifier: Modifier, text: String, state: String, detail: String) = Row(modifier.fillMaxWidth(), Arrangement.spacedBy(s(2))) {
    Box(Modifier.height(letters(Size.XS) * 1.618f), Alignment.Center) {
        when (state) {
            "running" -> Spinner(s(3))
            "done" -> Icon("check", size = s(3), tint = C.success)
            "denied" -> Icon("ban", size = s(3), tint = C.mutedText)
            else -> Icon("x", size = s(3), tint = C.danger)
        }
    }
    Column(Modifier.weight(1f)) {
        Txt(text, size = Size.XS)
        if (detail.isNotEmpty()) Txt(detail, size = Size.XS, color = if (state == "denied") C.mutedText else C.danger)
    }
}

@Composable
fun Turned(m: Mobile, window: Window, talk: Talk, bot: JSONObject, row: JSONObject, look: Triple<Color, Color, Color?>) = CompositionLocalProvider(LocalInk provides C.foreground, LocalHalo provides null) {
    when (row.text("kind")) {
        "error" -> Fault(m, window, row.text("text"), talk.takeIf { row.optBoolean("again") && m.writes && !talk.running }, row.text("signIn"))
        "choices" -> Options(m, talk, row)
        "refs" -> Wrap(Modifier.fillMaxWidth().testTag("refs"), s(1), end = true) { for (one in row.rows("rows")) SentRef(m, talk, one) }
        "files" -> SentFiles(m, talk, row.optInt("at"), row.rows("rows"), row.text("seat"), made = row.optBoolean("made"))
        "agent" -> Continue(m, window, row)
        "talk" -> Replied(m, row.text("title"), "terminal", row, look, false, tr("返事をコピー"), end = "chevron-right", open = { m.exchange(talk, bot, row, window) }) {
            val last = talk.history.lastOrNull { it.text("kind") == "talk" && it.obj("run").toString() == row.obj("run").toString() }
            if (last?.optInt("at") == row.optInt("at")) Continue(m, window, row)
        }
        "thread" -> Replied(m, row.text("title"), if (row.optBoolean("failed")) "circle-x" else "circle-check", row, look, row.optBoolean("failed"), tr("結果をコピー"), end = "", open = { m.openChat(row.text("bot").ifEmpty { talk.bot }, row.text("chat")) }) {}
        "agents" -> Batch(m, talk, row)
    }
}

@Composable
private fun Fault(m: Mobile, window: Window, text: String, again: Talk?, signIn: String) {
    val layers = LocalLayers.current
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Column(Modifier.fillMaxWidth().keep { bounds = it }.clip(RoundedCornerShape(Round.md)).background(C.danger)) {
        Box(
            Modifier.fillMaxWidth()
                .tap(tag = "turn-error", hold = { layers.menu(bounds, listOf(Choice(tr("エラーをコピー"), "copy") { m.copy(text) }), Corner.Free) }) {}
                .padding(horizontal = s(2), vertical = s(1)),
        ) { Txt(text, color = C.dangerText) }
        if (again != null) Row(Modifier.fillMaxWidth().padding(start = s(2), end = s(2), bottom = s(2)), Arrangement.spacedBy(s(2))) {
            FaultKey("refresh-cw", tr("もう一度"), "again", false) { again.again() }
            FaultKey("arrow-left-right", tr("別のサービスで"), "again-else", true) { resendElsewhere(m, layers, again) }
        }
        if (again != null && m.mirrored && signIn.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(start = s(2), end = s(2), bottom = s(2))) {
            FaultKey("terminal", tr("ターミナルでサインイン"), "sign-in", false) {
                m.run {
                    val made = m.send(native("sign_in", "service" to signIn, "bot" to again.bot, "chat" to again.id))
                    window.terminal.show(m, made.text("pc"), made.getLong("terminal"), tr("サインイン", "terminal"))
                    window.go(Place("terminal"))
                }
            }
        }
    }
}

@Composable
private fun RowScope.FaultKey(icon: String, label: String, tag: String, filled: Boolean, run: () -> Unit) {
    val ink = if (filled) C.danger else C.dangerText
    val base = if (filled) C.dangerText else Color.Transparent
    val active = if (filled) C.dangerText.copy(alpha = .8f) else C.dangerPressed
    val shape = RoundedCornerShape(99.dp)
    Row(
        Modifier.weight(1f).heightIn(min = TOUCH).press(tag, label, true, base, active, 99.dp, run = run)
            .then(if (filled) Modifier else Modifier.border(1.dp, C.dangerText.copy(alpha = .6f), shape))
            .padding(horizontal = s(2)),
        Arrangement.spacedBy(s(1.5f), Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        Icon(icon, size = grip(rem(.875f)), tint = ink)
        Txt(label, color = ink, lines = 1)
    }
}

@Composable
private fun Options(m: Mobile, talk: Talk, row: JSONObject) = Wrap(Modifier.fillMaxWidth().testTag("choices"), s(2)) {
    val open = row.optBoolean("open") && m.writes && !talk.running
    for (option in row.rows("options")) {
        val text = option.text("text")
        Btn(text, if (option.optBoolean("on")) "check" else "", enabled = open, tag = "choice:$text", wraps = true) { talk.pick(text) }
    }
}

@Composable
private fun SentRef(m: Mobile, talk: Talk, one: JSONObject) = Chip(one.text("icon"), one.text("name"), "ref:${one.text("name")}", tint(one.text("tint"), C.foreground)) {
    val go = one.optJSONObject("go")
    if (go == null) talk.fault = one.text("gone") else m.go(go)
}

@Composable
private fun Chip(icon: String, name: String, tag: String, tint: Color = C.foreground, run: () -> Unit) = BoxWithConstraints {
    Row(
        Modifier.widthIn(max = maxWidth * .9f).press(tag, name, base = C.background, active = C.pressed, corner = Round.lg, run = run)
            .heightIn(min = s(8)).edge(1.dp, C.border, RoundedCornerShape(Round.lg)).padding(horizontal = s(2)),
        Arrangement.spacedBy(s(1.5f)), Alignment.CenterVertically,
    ) {
        Icon(icon, size = s(4), tint = tint)
        Txt(name, Modifier.weight(1f, fill = false), lines = 1)
    }
}

@Composable
fun SentFiles(m: Mobile, talk: Talk, at: Int?, rows: List<JSONObject>, seat: String = "", made: Boolean = false) = Wrap(Modifier.fillMaxWidth().testTag("files"), s(1), end = !made) {
    for (one in rows) Row(horizontalArrangement = Arrangement.spacedBy(s(1)), verticalAlignment = Alignment.CenterVertically) {
        SentFile(m, talk, at, one, seat = seat)
        if (made && one.text("name").endsWith(".mp3")) Voice(m, "${m.profile}.${talk.id}.$seat.$at.${one.optInt("n")}", native("chat_file", "id" to talk.id, "bot" to talk.bot, "at" to at, "seat" to seat, "n" to one.optInt("n"), "shelf" to ""), one.text("name"))
    }
}

private object Spoken {
    var playing by mutableStateOf("")
        private set
    private var player: MediaPlayer? = null

    fun toggle(m: Mobile, key: String, ask: JSONObject) {
        val stops = playing == key
        stop()
        if (stops) return
        playing = key
        m.run {
            val next = MediaPlayer()
            try {
                m.copied(ask) { file, _ ->
                    file.inputStream().use { next.setDataSource(it.fd) }
                    offMain { next.prepare() }
                }
                if (playing != key) return@run next.release()
                next.setOnCompletionListener { if (player === next) stop() }
                next.start()
                player = next
            } catch (failure: Throwable) {
                next.release()
                if (playing == key) stop()
                throw failure
            }
        }
    }

    private fun stop() {
        player?.release()
        player = null
        playing = ""
    }
}

@Composable
private fun Voice(m: Mobile, key: String, ask: JSONObject, name: String) {
    val on = Spoken.playing == key
    Btn(icon = if (on) "square" else "play", size = Big.S, tip = if (on) tr("停止") else tr("再生"), tag = "play:$name") { Spoken.toggle(m, key, ask) }
}

@Composable
fun HeldFile(m: Mobile, talk: Talk, file: Held, drop: () -> Unit) = Line(
    Modifier.clip(RoundedCornerShape(Round.md)).background(C.secondary).padding(start = s(if (file.part?.optBoolean("image") == true) .5f else 2f)).heightIn(min = TOUCH), s(1),
) {
    val part = file.part
    if (part == null) Spinner(rem(.75f)) else if (part.optBoolean("image")) SentFile(m, talk, null, part, u(44)) else Icon(part.text("icon"), size = s(3))
    Txt(part?.text("name") ?: file.name, Modifier.widthIn(max = 220.dp), Size.XS, lines = 1)
    RemoveX(tr("ファイルを外す"), run = drop)
}

@Composable
private fun SentFile(m: Mobile, talk: Talk, at: Int?, one: JSONObject, size: Dp = PICTURE, seat: String = "") {
    val name = one.text("name")
    val shelf = if (at == null) one.text("path") else ""
    val key = if (at == null) "${m.profile}.$shelf" else "${m.profile}.${talk.id}.${seat.ifEmpty { "$at" }}.${one.optInt("n")}"
    val ask = native("chat_file", "id" to talk.id, "bot" to talk.bot, "at" to at, "seat" to seat, "n" to one.optInt("n"), "shelf" to shelf)
    val open = { choose: Boolean ->
        m.run {
            val file = File(File(File(m.cache, "open").apply { mkdirs() }, UUID.randomUUID().toString()).apply { mkdir() }, name.substringAfterLast('/').ifEmpty { "file" })
            m.send(ask.with("path" to file.absolutePath))
            Files.open(m.getApplication(), file, choose)
        }
    }
    var image by remember(key) { mutableStateOf(Pictures.ready(key)) }
    if (one.optBoolean("image")) LaunchedEffect(key) {
        if (image == null) try { image = Pictures.load(m, key, ask) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) { }
    }
    val shown = image ?: return Chip(one.text("icon"), name, "file:$name") { open(false) }
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val shape = RoundedCornerShape(Round.lg)
    Box(Modifier.size(size).keep { bounds = it }.clip(shape).edge(1.dp, C.border, shape).tap(tag = "file:$name", label = name, hold = { m.pictureMenu(bounds) { open(true) } }) { open(false) }) {
        Image(shown, name, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    }
}

@Composable
fun Continue(m: Mobile, window: Window, row: JSONObject, size: Big = Big.M, done: () -> Unit = {}) {
    val copy = { at: Rect -> m.layers.menu(at, listOf(Choice(tr("再開のコマンドをコピー"), "copy") { m.copy(row.text("command")) }), Corner.Free) }
    if (m.mirrored && m.writes) Btn(tr("{name} で続ける", "name" to row.text("name")), "terminal", size = size, tag = "continue-run", hold = copy) {
        m.run {
            val made = m.send(native("continue_run", "run" to row.obj("run")))
            done()
            window.terminal.show(m, made.text("pc"), made.getLong("terminal"), row.text("name"))
            window.go(Place("terminal"))
        }
    }
}

@Composable
private fun Replied(m: Mobile, title: String, icon: String, row: JSONObject, look: Triple<Color, Color, Color?>, failed: Boolean, copies: String, end: String, open: () -> Unit, more: @Composable () -> Unit) {
    val layers = LocalLayers.current
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val (fill, text, line) = look
    val shape = RoundedCornerShape(u(18))
    val tint = when (icon) { "circle-x" -> C.danger; "circle-check" -> C.success; else -> C.mutedText }
    Stack(Modifier.fillMaxWidth().testTag("replied"), s(2)) {
        Box(Modifier.fillMaxWidth(), Alignment.Center) {
            Row(
                Modifier.press("open:$title", title, active = C.pressed, corner = Round.md, run = open).heightIn(min = s(7)).padding(horizontal = s(2)),
                Arrangement.spacedBy(s(1.5f)), Alignment.CenterVertically,
            ) {
                Icon(icon, size = s(3.5f), tint = tint)
                Quiet(title, Modifier.weight(1f, fill = false), lines = 1)
                if (row.text("time").isNotEmpty()) Txt(row.text("time"), size = Size.XS, color = C.mutedText, mono = true, lines = 1)
                if (end.isNotEmpty()) Icon(end, size = s(3.5f), tint = C.mutedText)
            }
        }
        Column(
            Modifier.fillMaxWidth().keep { bounds = it }.clip(shape).background(fill).then(line?.let { Modifier.edge(1.dp, it, shape) } ?: Modifier)
                .tap(tag = "reply", hold = { layers.menu(bounds, listOf(Choice(copies, "copy") { m.copy(row.text("text")) }), Corner.Free) }) {}
                .padding(horizontal = s(4), vertical = s(3)),
        ) {
            CompositionLocalProvider(LocalInk provides text) {
                val blocks = row.rows("prose")
                if (blocks.isEmpty()) Txt(row.text("text"), color = if (failed) C.danger else text) else Prose(m, blocks, color = text, wide = true)
            }
        }
        more()
    }
}

private fun Mobile.exchange(talk: Talk, bot: JSONObject, row: JSONObject, window: Window) = layers.dialog("${bot.text("name")} ⇄ ${row.text("name")}") { layer ->
    val run = row.obj("run").toString()
    for (one in talk.history) if (one.text("kind") == "talk" && one.obj("run").toString() == run) {
        Quiet(bot.text("name"))
        Box(Modifier.fillMaxWidth(.9f).clip(RoundedCornerShape(u(18))).background(C.secondary).padding(horizontal = s(4), vertical = s(2))) { Txt(one.text("asked")) }
        Quiet(one.text("name"))
        val shape = RoundedCornerShape(u(18))
        Box(Modifier.fillMaxWidth().clip(shape).edge(1.dp, C.border, shape).padding(horizontal = s(4), vertical = s(3))) { Prose(this@exchange, one.rows("prose"), wide = true) }
    }
    Continue(this@exchange, window, row) { layers.close(layer) }
}

@Composable
private fun Batch(m: Mobile, talk: Talk, row: JSONObject) = Column(Modifier.fillMaxWidth().rise(Rise.Low, Round.md).panel(C.background, C.border, Round.md).testTag("agents")) {
    Line(Modifier.fillMaxWidth().padding(horizontal = s(2), vertical = s(1))) {
        Icon("terminal", size = s(3), tint = if (row.optBoolean("failed")) C.danger else C.mutedText)
        Txt(row.text("text"), size = Size.XS, lines = 1)
        Quiet(row.text("note"), Modifier.weight(1f), lines = 1)
    }
    for (job in row.rows("rows")) Row(
        Modifier.fillMaxWidth().topLine().press("job:${job.text("name")}", job.text("name"), active = C.accent) {
            val go = job.optJSONObject("go")
            if (go == null) talk.fault = job.text("gone") else m.go(go)
        }.padding(horizontal = s(2), vertical = s(1)),
        Arrangement.spacedBy(s(2)),
    ) {
        Box(Modifier.weight(1f)) { StepLine(job.text("name"), job.text("state"), job.text("detail"), holds = false) }
        if (job.text("time").isNotEmpty()) Txt(job.text("time"), size = Size.XS, color = C.mutedText, mono = true, lines = 1)
    }
}
