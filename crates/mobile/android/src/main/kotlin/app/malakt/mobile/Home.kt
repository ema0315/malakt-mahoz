package app.malakt.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import org.json.JSONObject

@Composable
fun HomePage(m: Mobile, window: Window) {
    val home = view(m, screen("home", "mine" to window.mine)) ?: return
    val scroll = rememberScrollState()
    Column(
        Modifier.fillMaxSize().clearOfKeys().fadingBar(scroll).verticalScroll(scroll).foot().padding(start = EDGE, end = EDGE, top = s(6), bottom = s(6)).testTag("home"),
        Arrangement.spacedBy(s(3)),
    ) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(3)), Alignment.CenterVertically) {
            Txt(tr("期限が近いタスク", "home"), Modifier.weight(1f).heads(), Size.LG, bold = true, lines = 1)
            Row(
                Modifier.flips(window.mine).press("due-mine", corner = Round.md, role = Role.Checkbox) { window.mine = !window.mine }.heightIn(min = 32.dp),
                Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
            ) {
                Tick(window.mine)
                Txt(tr("自分の担当だけ"), lines = 1)
            }
        }
        val due = home.rows("due")
        if (due.isEmpty()) Box(Modifier.fillMaxWidth().dashed(C.border, Round.lg).padding(s(4))) { Quiet(home.text("empty"), size = Size.SM) }
        else {
            val shape = RoundedCornerShape(Round.lg)
            val list = rememberScrollState()
            Column(
                Modifier.fillMaxWidth().clip(shape).background(glass(C.popover)).edge(1.dp, C.border, shape)
                    .then(if (due.size > 8) Modifier.height(ROW * 8).fadingBar(list).verticalScroll(list) else Modifier),
            ) { due.forEachIndexed { index, task -> DueRow(m, window, task, index < due.lastIndex) } }
        }
        Txt(tr("ワークスペース"), Modifier.padding(top = s(6)).heads(), Size.LG, bold = true)
        for (space in home.rows("spaces")) SpaceCard(space) { window.go(Place("list", space.text("id"))) }
    }
}

@Composable
private fun DueRow(m: Mobile, window: Window, task: JSONObject, line: Boolean) {
    val due = task.obj("due")
    Row(
        Modifier.fillMaxWidth().press("due:${task.text("id")}", active = C.listHover) { window.task = task.text("id") }
            .heightIn(min = ROW).then(if (line) Modifier.bottomLine() else Modifier).padding(horizontal = s(3), vertical = s(1)),
        Arrangement.spacedBy(s(3)), Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(s(.5f))) {
            Row(horizontalArrangement = Arrangement.spacedBy(s(1.5f)), verticalAlignment = Alignment.CenterVertically) {
                Txt(task.text("title"), Modifier.weight(1f, fill = false), Size.BASE, lines = 1)
                if (task.optBoolean("readonly")) Icon("lock", size = u(12), tint = C.mutedText)
            }
            Txt(due.text("text"), color = C.tone(due.text("tone")), lines = 1)
        }
        StatusBadge(task.obj("status"), Modifier.width(u(76)))
    }
}

@Composable
private fun SpaceCard(space: JSONObject, run: () -> Unit) = Row(
    Modifier.fillMaxWidth().then(if (Look.scene.isEmpty()) Modifier.rise(Rise.Low, Round.lg) else Modifier)
        .press("card:${space.text("id")}", base = glass(C.popover), corner = Round.lg, run = run)
        .edge(1.dp, C.border, RoundedCornerShape(Round.lg)).padding(start = s(2), top = s(2), bottom = s(2), end = s(3)),
    Arrangement.spacedBy(s(2.5f)), Alignment.CenterVertically,
) {
    Box(Modifier.size(u(44)).clip(RoundedCornerShape(Round.md)).background(C.muted), contentAlignment = Alignment.Center) {
        Icon(space.text("icon"), size = u(32), tint = tint(space.text("tint"), C.foreground))
    }
    Column(Modifier.weight(1f)) {
        Txt(space.text("name"), size = Size.BASE, bold = true, lines = 1)
        if (space.text("date").isNotEmpty()) Quiet(space.text("date"), size = Size.SM, lines = 1)
    }
    Icon("chevron-right", size = rem(.875f), tint = C.mutedText)
}
