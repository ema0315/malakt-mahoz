package app.malakt.mobile

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size as Extent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

private const val RING = 2.5f

class Usage(private val m: Mobile, private val talk: Talk) {
    var shown by mutableStateOf<JSONObject?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    private var turn = 0

    val place get() = talk.served().let { listOf(m.profile, talk.id, it.id, it.model, it.ready, it.own.token.hashCode(), talk.running, m.stamp) }

    private fun values(): JSONObject {
        if (m.mirrored) return JSONObject()
        val served = talk.served()
        val config = served.config ?: return json("model" to served.model)
        return JSONObject(talk.fields(served, config))
    }

    private suspend fun ask(how: String): JSONObject? {
        val turn = ++turn
        val ask = native("usage", "bot" to talk.bot, "chat" to talk.id, "how" to how, "values" to values())
        val said = try { m.send(ask).optJSONObject("usage") }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Away) { return null }
        catch (failure: Exception) { shown?.with("fault" to failure.message.orEmpty(), "loading" to false) }
        if (turn == this.turn) shown = said
        return said
    }

    suspend fun follow() {
        var said = ask("now")
        while (said != null) {
            val wait = if (said.optBoolean("loading")) 0 else said.optLong("again")
            if (wait == 0L && !said.optBoolean("loading")) return
            delay(wait * 1000)
            said = ask("see")
            if (said?.optBoolean("loading") == true) return
        }
    }

    fun look(how: String) {
        if (busy) return
        busy = how == "retry"
        m.scope.launch { try { ask(how) } finally { busy = false } }
    }
}

@Composable
fun Meter(m: Mobile, talk: Talk) {
    val layers = LocalLayers.current
    val usage = talk.usage
    LaunchedEffect(usage.place) { usage.follow() }
    val shown = usage.shown ?: return
    val face = shown.obj("face")
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Row(
        Modifier.keep { bounds = it }.press("usage", shown.text("label"), active = C.pressed, corner = Round.md) {
            usage.look("open")
            layers.popup(bounds, Corner.BottomLeft) { usage.shown?.let { now -> UsagePanel(m, usage, now) } }
        }.heightIn(min = TOUCH).widthIn(max = 220.dp).padding(horizontal = s(1.5f)),
        Arrangement.spacedBy(s(1.5f)), Alignment.CenterVertically,
    ) {
        if (face.has("ring")) Ring(face.getDouble("ring"), C.tone(face.text("tone")))
        val text = face.text("text")
        val quiet = !shown.has("head")
        if (text.isNotEmpty()) Txt(text, size = if (quiet) Size.XS else Size.SM, color = if (quiet) C.mutedText else C.secondaryText, mono = quiet, lines = 1, leading = 1.25f)
    }
}

@Composable
private fun Ring(percent: Double, color: Color) {
    val track = C.muted
    Canvas(Modifier.size(u(16))) {
        val wide = RING.dp.toPx()
        val room = Extent(size.width - wide, size.height - wide)
        val at = Offset(wide / 2, wide / 2)
        drawArc(track, 0f, 360f, false, at, room, style = Stroke(wide))
        if (percent > 0) drawArc(color, -90f, (percent.coerceAtMost(100.0) * 3.6).toFloat(), false, at, room, style = Stroke(wide))
    }
}

@Composable
private fun UsagePanel(m: Mobile, usage: Usage, shown: JSONObject) = Popover(Modifier.width(u(300)), pad = 0.dp, corner = Round.md) {
    val head = shown.optJSONObject("head")
    val context = shown.optJSONObject("context")
    val shell = shown.text("shell")
    var asked by remember { mutableStateOf(false) }
    var copied by remember { mutableStateOf(false) }
    val clipboard = LocalClipboardManager.current
    if (head != null) Stack(Modifier.fillMaxWidth().padding(horizontal = s(4), vertical = s(3)), s(3)) {
        Line(Modifier.fillMaxWidth(), s(1)) {
            Txt(head.text("name"), lines = 1)
            Badged.of(head)?.let { Mark(it) }
            if (head.text("sub").isNotEmpty()) Quiet(head.text("sub"), Modifier.weight(1f), Size.SM, 1) else Box(Modifier.weight(1f))
            val page = head.text("page")
            if (page.isNotEmpty()) Btn(icon = "external-link", fill = Fill.Ghost, size = Big.S, tip = tr("使用量のページ"), tag = "usage-page") { m.browse(page) }
        }
        if (shown.optBoolean("waiting")) Quiet("…", size = Size.SM)
        val rows = shown.rows("rows")
        for (row in rows.filter { it.text("kind") != "model" }) UsageRow(row)
        val models = rows.filter { it.text("kind") == "model" }
        if (models.isNotEmpty()) {
            Box(Modifier.fillMaxWidth().height(1.dp).background(C.border))
            Stack(Modifier.fillMaxWidth(), s(1.5f)) { for (row in models) UsageRow(row) }
        }
        val fault = shown.text("fault")
        if (fault.isNotEmpty()) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(2)), Alignment.Top) {
            Icon("circle-alert", Modifier.padding(top = u(3)), size = u(14), tint = C.mutedText)
            Stack(Modifier.weight(1f), s(1)) {
                Line(gap = s(1)) {
                    Quiet(fault, size = Size.SM)
                    if (shown.has("help")) Btn(icon = "circle-question-mark", fill = Fill.Ghost, size = Big.S, tip = tr("取得できない理由"), tag = "usage-help") {
                        asked = !asked
                        copied = false
                    }
                }
                if (shown.text("note").isNotEmpty()) Quiet(shown.text("note"))
            }
            Btn(icon = "rotate-cw", fill = Fill.Ghost, size = Big.S, tip = tr("再読み込み"), tag = "usage-retry", busy = usage.busy) { usage.look("retry") }
        }
        val help = shown.optJSONObject("help")
        if (fault.isNotEmpty() && asked && help != null) Stack(Modifier.fillMaxWidth(), s(2)) {
            Quiet(help.text("why"))
            Line(Modifier.fillMaxWidth(), s(2)) {
                Txt(tr("AI に送るプロンプト"), Modifier.weight(1f), lines = 1)
                Btn(tr("コピー"), if (copied) "check" else "copy", tag = "usage-copy") {
                    clipboard.setText(AnnotatedString(help.text("prompt")))
                    copied = true
                }
            }
            Txt(help.text("prompt"), size = Size.XS)
        }
    }
    if (head != null && (context != null || shell.isNotEmpty())) Box(Modifier.fillMaxWidth().height(1.dp).background(C.border))
    if (context != null || shell.isNotEmpty()) Stack(Modifier.fillMaxWidth().padding(horizontal = s(4), vertical = s(3)), s(3)) {
        if (context != null) ContextGauge(context)
        if (shell.isNotEmpty()) Told(tr("シェル"), shell, mono = false)
    }
}

@Composable
private fun Told(label: String, text: String, before: String = "", mono: Boolean = true) =
    Line(Modifier.fillMaxWidth().semantics(mergeDescendants = true) { contentDescription = "$label $text" }, s(2)) {
        Txt(label, Modifier.weight(1f), lines = 1)
        if (before.isNotEmpty()) Quiet(before, lines = 1)
        Txt(text, size = Size.XS, color = C.foreground, mono = mono, lines = 1)
    }

@Composable
private fun UsageRow(row: JSONObject) = Stack(Modifier.fillMaxWidth(), s(1.5f)) {
    Told(row.text("label"), row.text("text"), row.text("reset"))
    if (row.text("kind") == "window") Box(Modifier.fillMaxWidth().height(u(6)).clip(CircleShape).background(C.muted)) {
        val used = (row.getDouble("percent") / 100).toFloat()
        if (used > 0) Box(Modifier.fillMaxWidth(used).fillMaxHeight().clip(CircleShape).background(C.tone(row.text("tone"))))
    }
}

@Composable
private fun partColor(part: JSONObject): Color {
    val colors = part.strings("colors")
    return if (colors.size < 2) C.mutedText else hex(colors[if (C.dark) 1 else 0])
}

@Composable
private fun ContextGauge(context: JSONObject) = Stack(Modifier.fillMaxWidth(), s(2)) {
    Told(context.text("label"), context.text("text"))
    val parts = context.rows("parts")
    val left = 1f - parts.sumOf { it.getDouble("share") }.toFloat()
    Row(Modifier.fillMaxWidth().height(u(6)), Arrangement.spacedBy(u(2))) {
        for (part in parts) Box(Modifier.weight(part.getDouble("share").toFloat().coerceAtLeast(.004f)).fillMaxHeight().clip(CircleShape).background(partColor(part)))
        if (left > 0) Box(Modifier.weight(left).fillMaxHeight().clip(CircleShape).background(C.muted))
    }
    Stack(Modifier.fillMaxWidth(), s(1)) {
        for (part in parts) Line(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, s(2)) {
            Box(Modifier.size(u(8)).clip(RoundedCornerShape(u(2))).background(partColor(part)))
            Txt(part.text("label"), Modifier.weight(1f), Size.XS, lines = 1)
            Txt(part.text("count"), size = Size.XS, mono = true, lines = 1)
        }
    }
}
