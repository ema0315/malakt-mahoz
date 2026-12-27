package app.malakt.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.util.UUID
import org.json.JSONObject

class Strip(private val order: () -> List<String>, private val active: () -> String, private val settle: (List<String>, String, List<String>) -> Unit) {
    class Piece(val group: JSONObject?, val tabs: List<Pair<Int, String>>)

    private val key = UUID.randomUUID().toString()
    var groups by mutableStateOf(emptyList<JSONObject>())
        private set

    var lead: ((JSONObject) -> Unit)? = null

    private fun ask(what: JSONObject) = JSONObject(Main.call("", what.with("groups" to groups, "order" to order(), "active" to active()).toString()))

    fun run(what: JSONObject): Int {
        lead?.let { lead ->
            if (what.text("strip") != "tidy") lead(what)
            return 0
        }
        val said = ask(what)
        groups = said.rows("groups")
        settle(said.strings("order"), said.text("active"), said.strings("closed"))
        return said.optInt("made")
    }

    fun tidy() {
        if (groups.isNotEmpty()) run(json("strip" to "tidy"))
    }

    fun restore(rows: List<JSONObject>) {
        if (groups.toString() != rows.toString()) groups = rows
    }

    fun group(tab: String) = groups.firstOrNull { tab in it.strings("tabs") }

    private fun hides(tab: String) = group(tab)?.optBoolean("collapsed") == true

    fun step(from: Int, by: Int): Int {
        val tabs = order()
        var at = from
        do at = (at + by + tabs.size) % tabs.size while (at != from && hides(tabs[at]))
        return at
    }

    val pieces: List<Piece>
        get() {
            val made = mutableListOf<Piece>()
            order().forEachIndexed { index, tab ->
                val group = group(tab)
                val last = made.lastOrNull()
                if (group != null && last?.group?.optInt("id") == group.optInt("id")) made[made.lastIndex] = Piece(group, last.tabs + (index to tab))
                else made += Piece(group, listOf(index to tab))
            }
            return made
        }

    fun name(group: Int) = "group:$key:$group"

    private fun choices(m: Mobile, what: JSONObject): List<Choice> = m.choices(ask(what).rows("items")) { set ->
        if (set.has("name")) m.naming = name(set.getInt("name"))
        else run(set).let { made -> if (made > 0) m.naming = name(made) }
    }

    fun choices(m: Mobile, tab: String) = choices(m, json("strip" to "tab_menu", "tab" to tab))

    fun choices(m: Mobile, group: Int) = choices(m, json("strip" to "group_menu", "group" to group))
}

@Composable
fun StripRow(m: Mobile, strip: Strip, gap: Dp, tab: @Composable (Int) -> Unit) {
    for (piece in strip.pieces) {
        val group = piece.group
        if (group == null) for ((index, key) in piece.tabs) key(key) { tab(index) }
        else key(group.optInt("id")) {
            val tint = hex(group.text("tint"))
            Row(
                Modifier.background(tint.copy(alpha = .14f), CircleShape).border(1.dp, tint.copy(alpha = .7f), CircleShape).padding(horizontal = 2.dp),
                Arrangement.spacedBy(gap), Alignment.CenterVertically,
            ) {
                GroupChip(m, strip, group, piece.tabs.size, tint)
                if (!group.optBoolean("collapsed")) for ((index, key) in piece.tabs) key(key) { tab(index) }
            }
        }
    }
}

@Composable
private fun GroupChip(m: Mobile, strip: Strip, group: JSONObject, count: Int, tint: Color) {
    val id = group.optInt("id")
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Line(
        Modifier.padding(vertical = 2.dp).keep { bounds = it }.press(
            "group:$id", group.text("name"), base = tint, active = tint.copy(alpha = .7f), corner = 99.dp,
            hold = { m.layers.menu(bounds, strip.choices(m, id), Corner.Free) },
        ) { strip.run(json("strip" to "fold", "group" to id)) }.height(u(22)).padding(horizontal = s(2.5f)),
        s(1),
    ) {
        Ink(Color.White) {
            Name(m, strip.name(id), group.text("name"), Modifier.widthIn(max = 130.dp), Size.XS) { strip.run(json("strip" to "rename", "group" to id, "name" to it)) }
            if (group.optBoolean("collapsed")) Txt(
                count.toString(), Modifier.background(Color.White.copy(alpha = .25f), CircleShape).padding(horizontal = s(1.5f)).testTag("group-count:$id"), Size.XS, lines = 1,
            )
        }
    }
}
