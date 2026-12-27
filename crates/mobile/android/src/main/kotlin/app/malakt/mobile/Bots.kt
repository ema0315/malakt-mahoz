package app.malakt.mobile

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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

@Composable
fun BotsEditor(m: Mobile, about: String) {
    var open by rememberSaveable { mutableStateOf(about) }
    var fresh by remember { mutableStateOf("") }
    val blur = LocalFocusManager.current
    val rows = view(m, screen("bots"))?.rows("rows") ?: return
    val ids = rows.map { it.text("id") }
    val bodies = remember(m.stamp, m.profile) { mutableStateMapOf<String, JSONObject>() }
    LaunchedEffect(bodies, ids) {
        for (id in ids) if (id != open) {
            try { bodies[id] = m.read(screen("bot", "id" to id)) }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { }
        }
    }
    Stack(Modifier.fillMaxWidth()) {
        Btn(icon = "plus", modifier = Modifier.align(Alignment.End), fill = Fill.Ghost, size = Big.S, tip = tr("bot を追加"), tag = "bot-add") {
            blur.clearFocus()
            m.act("make", "kind" to "bot") {
                open = it.text("id")
                fresh = open
            }
        }
        Column(Modifier.fillMaxWidth().panel(Color.Transparent, C.border, Round.md)) {
            rows.forEachIndexed { index, bot ->
                val id = bot.text("id")
                key(id) { BotRow(m, bot, index == 0, rows.size < 2, open == id, fresh == id, bodies[id]) { open = if (open == id) "" else id } }
            }
        }
    }
}

@Composable
private fun BotRow(m: Mobile, bot: JSONObject, first: Boolean, single: Boolean, open: Boolean, fresh: Boolean, body: JSONObject?, turn: () -> Unit) {
    val id = bot.text("id")
    Folding("bot-row:$id", first, open, turn, {
        Face(bot.with("main" to false), u(24), round = false)
        if (open) Typed(bot.text("name"), Modifier.weight(1f).padding(start = s(1)), tip = tr("bot の名前"), tag = "bot-name-input", small = false, start = fresh, all = true, must = true) {
            m.act("rename_bot", "id" to id, "text" to it)
        }
        else Txt(bot.text("name"), Modifier.weight(1f), lines = 1)
    }, {
        if (bot.optBoolean("main")) Box(Modifier.size(TOUCH).semantics { contentDescription = tr("メイン") }, contentAlignment = Alignment.Center) { MainStar(grip(rem(.875f))) }
        else if (open) Btn(icon = "star", fill = Fill.Ghost, size = Big.XS, tip = tr("メインにする"), tag = "bot-main:$id", tint = C.mutedText) { m.act("main_bot", "id" to id) }
        else if (!Look.big) Spacer(Modifier.size(TOUCH))
        if (!open && !single && !Look.big) Spacer(Modifier.size(TOUCH))
        if (open && !single) Btn(icon = "trash", fill = Fill.Ghost, size = Big.XS, tip = tr("削除"), tag = "bot-delete:$id") {
            turn()
            m.drop("bot", id, bot.text("name"))
        }
    }, 0.dp) { BotBody(m, id, body) }
}

@Composable
private fun Titled(name: String, content: @Composable ColumnScope.() -> Unit) = Stack(Modifier.fillMaxWidth(), s(1)) {
    Quiet(name)
    content()
}

@Composable
private fun Option(on: Boolean, tip: String, tag: String, width: Dp = u(40), run: () -> Unit, content: @Composable BoxScope.() -> Unit) = Box(
    Modifier.size(width, u(40)).press(tag, tip, active = C.secondaryHover, corner = Round.md, run = run)
        .border(1.dp, if (on) C.foreground else Color.Transparent, RoundedCornerShape(Round.md)).semantics { selected = on },
    contentAlignment = Alignment.Center, content = content,
)

@Composable
private fun BotBody(m: Mobile, id: String, ready: JSONObject?) {
    val bot = view(m, screen("bot", "id" to id), ready) ?: return
    Stack(Modifier.fillMaxWidth(), s(3)) {
        Titled(tr("インストラクション")) {
            val row = bot.obj("instructions")
            Typed(row.text("value"), Modifier.fillMaxWidth().height(u(140)), tr("例: 敬語で短く答える。タスクの期限には厳しく"), row.text("name"), tag = "bot-instructions", lines = 2, small = false) { m.put(row, it) }
        }
        Titled(tr("アイコン")) { Emblem(m, id, bot) }
        Titled(tr("背景")) {
            Backings(m, bot.rows("backdrops"))
            Wrap(gap = s(1)) {
                for (row in bot.rows("effects")) Option(row.optBoolean("on"), row.text("name"), "bot-effect:${row.text("icon")}", run = { m.act(row.obj("act")) }) {
                    Icon(row.text("icon"), size = u(20))
                }
            }
            Shades(m, bot.grid("shadows"))
        }
        Titled(tr("吹き出し")) { for (side in bot.rows("bubbles")) Balloons(m, side) }
        Titled("AI") { Mind(m, m.talk(id)) }
        Titled(tr("毎日の声かけ")) {
            val row = bot.obj("checkIn")
            Central(row.text("text"), tag = "bot-check-in", tip = "${row.text("name")}: ${row.text("text")}") { m.setMenu(it, row.rows("menu")) {} }
        }
        val facts = bot.rows("memories")
        if (facts.isNotEmpty()) Titled(tr("覚えたこと")) {
            facts.forEachIndexed { index, fact ->
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1)), Alignment.Top) {
                    Txt(fact.text("text"), Modifier.weight(1f))
                    RemoveX(tr("忘れる"), "bot-forget:$index") { m.act(fact.obj("act")) }
                }
            }
        }
    }
}

@Composable
private fun Emblem(m: Mobile, id: String, bot: JSONObject) {
    val face = bot.obj("face")
    val icon = bot.text("icon")
    val color = bot.text("color")
    val keep = { next: String, tint: String -> m.act("bot_icon", "id" to id, "icon" to next.ifEmpty { null }, "color" to tint.ifEmpty { null }); Unit }
    Beside(u(68), s(3), u(140), label = {
        Box(
            Modifier.size(u(68)).press("bot-icon", tr("アイコンを変える"), base = C.background, active = C.secondaryHover, corner = Round.md) {
                m.iconDialog(tr("「{name}」のアイコン", "name" to face.text("name")), icon.ifEmpty { face.text("icon") }, color, keep)
            }.border(1.dp, C.border, RoundedCornerShape(Round.md)),
            contentAlignment = Alignment.Center,
        ) { Face(face.with("main" to false), u(56), round = false) }
    }) {
        Wrap(gap = s(1)) {
            Option(color.isEmpty(), tr("標準"), "bot-color:標準", run = { keep(icon, "") }) { Box(Modifier.size(u(24)).clip(CircleShape).background(C.foreground)) }
            for ((name, code) in palette) Option(color == name, name, "bot-color:$name", run = { keep(icon, name) }) {
                Box(Modifier.size(u(24)).clip(CircleShape).background(hex(code)))
            }
        }
    }
}

@Composable
private fun Backings(m: Mobile, rows: List<JSONObject>) = Wrap(gap = s(1)) {
    rows.forEachIndexed { index, row ->
        Option(row.optBoolean("on"), row.text("name"), "bot-backdrop:$index", u(64), { m.act(row.obj("act")) }) {
            val shape = RoundedCornerShape(u(4))
            Box(Modifier.size(u(58), u(34)).clip(shape).background(C.background).border(1.dp, C.border, shape), contentAlignment = Alignment.Center) {
                row.optJSONObject("look")?.let { Scene(it, Modifier.fillMaxSize()) }
                if (row.text("picture").isNotEmpty()) Icon(row.text("picture"), size = u(58))
            }
        }
    }
}

private fun opposite(code: String): Color {
    val value = code.drop(1).toIntOrNull(16) ?: 0
    val parts = listOf(value shr 16 and 255, value shr 8 and 255, value and 255)
    return if (parts.max() + parts.min() > 255) Color.Black else Color.White
}

@Composable
private fun Shades(m: Mobile, groups: List<List<JSONObject>>) {
    if (groups.isEmpty()) return
    val chosen = { look: String -> groups.flatten().firstOrNull { it.text("look") == look && it.optBoolean("on") } ?: JSONObject() }
    val ink = chosen("ink").text("value")
    val shade = chosen("shade").text("value")
    val around = if (ink.isEmpty()) C.background else opposite(ink)
    val letter = if (ink.isEmpty()) C.foreground else hex(ink)
    val cast = if (shade.isEmpty()) around else hex(shade)
    val alpha = chosen("alpha").optDouble("value", 1.0).toFloat()
    val lit = if (alpha > 0f) alpha else 1f
    val width = chosen("width").optDouble("value", 1.5)
    val blur = chosen("blur").optDouble("value", 1.5)
    Stack(gap = s(1)) {
        for (group in groups) Wrap(gap = s(1)) {
            group.forEachIndexed { index, row ->
                val look = row.text("look")
                val own = row.text("value")
                val value = row.optDouble("value", 0.0)
                Option(row.optBoolean("on"), row.text("name"), "bot-$look:$index", run = { m.act(row.obj("act")) }) {
                    when (look) {
                        "ink" -> Glyph(if (own.isEmpty()) C.foreground else hex(own), halo(if (own.isEmpty()) C.background else opposite(own), width, blur), Color(0xff808080))
                        "shade" -> Box(Modifier.size(u(24)).clip(CircleShape).background(if (own.isEmpty()) around else hex(own)).border(1.dp, C.border, CircleShape))
                        "alpha" -> Glyph(letter, halo(cast.copy(alpha = value.toFloat()), width, blur), letter)
                        "width" -> Glyph(letter, halo(cast.copy(alpha = lit), value, blur), letter)
                        else -> Glyph(letter, halo(cast.copy(alpha = lit), width, value), letter)
                    }
                }
            }
        }
    }
}

@Composable
private fun Glyph(ink: Color, halo: Shadow, ground: Color) = Box(
    Modifier.size(u(28)).clip(RoundedCornerShape(u(4))).background(ground), contentAlignment = Alignment.Center,
) { CompositionLocalProvider(LocalHalo provides halo) { Txt("A", size = Size.BASE, color = ink) } }

private fun contrast(one: Color, other: Color): Float {
    val pair = listOf(one.luminance(), other.luminance()).sorted()
    return (pair[1] + .05f) / (pair[0] + .05f)
}

private fun inkOn(fill: Color): Color {
    val best = { one: Color, other: Color -> if (contrast(fill, one) >= contrast(fill, other)) one else other }
    val themed = best(C.foreground, C.background)
    return if (contrast(fill, themed) >= 4.5f) themed else best(Color.Black, Color.White)
}

@Composable
private fun Balloons(m: Mobile, side: JSONObject) {
    val me = side.optBoolean("me")
    val name = side.text("name")
    Row(horizontalArrangement = Arrangement.spacedBy(s(1))) {
        Box(Modifier.padding(top = u(6)).size(u(28)).semantics { contentDescription = name }, contentAlignment = Alignment.Center) {
            Icon(side.text("icon"), size = u(18), tint = C.mutedText)
        }
        Wrap(gap = s(1)) {
            side.rows("rows").forEachIndexed { index, row ->
                val act = row.optJSONObject("act")
                if (act != null) Option(row.optBoolean("on"), name, "bot-bubble-${if (me) "me" else "bot"}:$index", run = { m.act(act) }) { Balloon(row, me) }
                else Box(Modifier.size(u(40)).border(1.dp, C.foreground, RoundedCornerShape(Round.md)), contentAlignment = Alignment.Center) { Balloon(row, me) }
            }
        }
    }
}

@Composable
private fun Balloon(row: JSONObject, me: Boolean) {
    val own = if (Look.dark && row.has("dark")) row.text("dark") else row.text("fill")
    val fill = if (own.isEmpty()) (if (me) C.primary else C.secondary) else hex(own)
    val ink = if (own.isEmpty()) (if (me) C.primaryText else C.foreground) else inkOn(fill)
    Column(
        Modifier.size(u(30), u(20)).panel(fill, C.border, u(9)).padding(horizontal = u(6)), Arrangement.spacedBy(u(3), Alignment.CenterVertically),
    ) {
        Box(Modifier.size(u(16), u(2)).clip(CircleShape).background(ink))
        Box(Modifier.size(u(10), u(2)).clip(CircleShape).background(ink))
    }
}

@Composable
private fun Mind(m: Mobile, talk: Talk) {
    val seat = Seat(m, talk, m.mindKey(talk.bot))
    val served = seat.served()
    val list = m.listed(served.own)
    val tuned = m.tuned(served)
    val agentic = served.own.agent
    LaunchedEffect(served.id) { if (!m.mirrored) m.listModels(served.own.copy(model = served.model)) }
    KnowMind(m, m.mindKey(talk.bot))
    Stack(Modifier.fillMaxWidth(), s(1)) {
        Wrap {
            Plain(served.name, tag = "bot-service", tip = tr("サービス: {name}", "name" to served.name), more = true, mark = served.mark) { at ->
                m.layers.popup(at) { layer ->
                    ServicePick(m, served.id) {
                        m.layers.close(layer)
                        m.choose(it, seat)
                    }
                }
            }
            Plain(m.modelName(served.own, served.model), tag = "bot-model", tip = tr("モデル: {name}", "name" to m.modelName(served.own, served.model)), more = true) { at ->
                m.layers.popup(at) { layer ->
                    ModelPick(m, served.own, served.model) {
                        m.layers.close(layer)
                        seat.model(it)
                    }
                }
            }
            if (tuned != null) Plain(tuned, tag = "bot-effort", tip = m.tunedTip(served), more = true) { at -> m.layers.menu(at, m.tuning(seat.served(), seat)) }
            if (agentic || m.mirrored) Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = tr("モデル一覧を更新"), tag = "bot-models", enabled = m.lists(served.own), busy = list?.busy == true) { m.listModels(served.own.copy(model = served.model), true) }
        }
        if ((agentic || m.mirrored) && !list?.fault.isNullOrEmpty()) Txt(list!!.fault, size = Size.XS, color = C.danger)
    }
}

@Composable
fun PeopleEditor(m: Mobile) {
    val rows = view(m, screen("people"))?.rows("rows") ?: return
    val blur = LocalFocusManager.current
    Stack(Modifier.fillMaxWidth(), s(3)) {
        Stack(Modifier.fillMaxWidth(), s(1)) { for (person in rows) key(person.text("id")) { PersonRow(m, person) } }
        Btn(tr("担当者を追加"), "plus", tag = "person-add") {
            blur.clearFocus()
            m.act("make", "kind" to "person") { m.naming = it.text("id") }
        }
    }
}

@Composable
private fun PersonRow(m: Mobile, person: JSONObject) {
    val id = person.text("id")
    val name = person.text("name")
    Line(Modifier.fillMaxWidth()) {
        Box(
            Modifier.weight(1f).press("person:$id", active = C.muted, corner = Round.md) { m.naming = id }.heightIn(min = u(34)).padding(horizontal = s(2) + 1.dp),
            contentAlignment = Alignment.CenterStart,
        ) { Name(m, id, name, Modifier.fillMaxWidth(), Size.BASE) { m.act("rename_person", "id" to id, "text" to it) } }
        if (person.optBoolean("self")) Txt(tr("自分"), size = Size.XS, color = C.primary, lines = 1)
        person.optJSONObject("scope")?.let { scope ->
            Btn(icon = scope.text("icon"), fill = Fill.Ghost, size = Big.XS, tip = scope.text("text"), tag = "person-scope:$id", place = { m.setMenu(it, scope.rows("menu")) {} }) {}
        }
        Btn(tr("削除"), fill = Fill.Ghost, size = Big.XS, tag = "person-delete:$id") { m.drop("person", id, name) }
    }
}
