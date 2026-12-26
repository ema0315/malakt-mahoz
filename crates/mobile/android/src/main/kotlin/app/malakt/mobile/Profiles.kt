package app.malakt.mobile

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import java.util.UUID

fun Mobile.profileMenu(at: Rect) {
    val m = this
    layers.popup(at, Corner.TopRight, u(8)) { layer -> ProfilePanel(m, layer) }
}

@Composable
private fun ProfilePanel(m: Mobile, layer: MenuLayer) {
    var naming by remember { mutableStateOf<String?>(null) }
    var text by remember { mutableStateOf("") }
    val rename = { key: String, name: String ->
        text = name
        naming = key
    }
    val save = {
        val key = naming
        naming = null
        if (key != null && text.isNotBlank()) { if (key.isEmpty()) m.selectProfile(UUID.randomUUID().toString(), text.trim()) else m.nameProfile(key, text) }
    }
    Popover(Modifier.width(u(280))) {
        Stack(Modifier.fillMaxWidth(), s(.5f)) {
            for (key in m.profiles.keys()) key(key) {
                val name = m.profiles.text(key)
                val here = key == m.profile
                if (naming == key) NameField("user", text, { text = it }, save)
                else Line(
                    Modifier.fillMaxWidth().press("profile:$key", base = if (here) C.accent else Color.Transparent, active = C.secondaryHover, corner = Round.md) {
                        if (here) m.layers.close(layer) else m.selectProfile(key)
                    }.heightIn(min = rem(2)).padding(start = s(2), end = s(1)),
                ) {
                    Icon(if (mirrors(key)) "monitor" else "user", size = rem(1))
                    val told = if (here && mirrors(key)) m.far.text("told") else ""
                    Column(Modifier.weight(1f).padding(vertical = if (told.isEmpty()) 0.dp else s(1))) {
                        Txt(name, lines = 1)
                        if (told.isNotEmpty()) Quiet(told, Modifier.testTag("profile-state"))
                    }
                    if (told.isNotEmpty()) SyncMark(m.signal, rem(1))
                    if (here) Icon("check", size = rem(.875f), tint = C.mutedText)
                    if (mirrors(key)) Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.XS, tip = tr("デバイス間同期"), tag = "profile-more:$key") {
                        m.layers.close(layer)
                        m.syncSheet(key)
                    } else {
                        if (here) Btn(icon = "monitor-up", fill = Fill.Ghost, size = Big.XS, tip = tr("PC に移譲"), tag = "profile-hand:$key") {
                            m.layers.close(layer)
                            m.handSheet()
                        }
                        Btn(icon = "pencil", fill = Fill.Ghost, size = Big.XS, tip = tr("名前を変更"), tag = "profile-rename:$key") { rename(key, name) }
                    }
                }
            }
        }
        Box(Modifier.fillMaxWidth().padding(s(1)).height(1.dp).background(C.border))
        if (naming == "") NameField("plus", text, { text = it }, save)
        else PanelLink("profile-add", "plus", tr("プロファイルを追加")) { rename("", "") }
        PanelLink("profile-sync", "refresh-cw", tr("デバイス間同期")) {
            m.layers.close(layer)
            m.addPc()
        }
    }
}

@Composable
private fun PanelLink(tag: String, icon: String, name: String, run: () -> Unit) =
    Line(Modifier.fillMaxWidth().press(tag, active = C.secondaryHover, corner = Round.md, run = run).heightIn(min = rem(2)).padding(horizontal = s(2))) {
        Icon(icon, size = rem(1), tint = C.mutedText)
        Txt(name, Modifier.weight(1f), lines = 1)
    }

@Composable
private fun NameField(icon: String, text: String, change: (String) -> Unit, save: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Round.md)).background(C.accent).heightIn(min = rem(2)).padding(start = s(2), end = s(1)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Icon(icon, size = rem(1), tint = if (icon == "plus") C.mutedText else C.accentText)
        Entry(text, change, Modifier.weight(1f), tip = tr("プロファイルの名前"), tag = "profile-name", small = true, focus = focus, all = true, leave = save, done = save)
    }
}
