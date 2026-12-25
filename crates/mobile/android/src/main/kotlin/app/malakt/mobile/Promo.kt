package app.malakt.mobile

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import kotlinx.coroutines.CancellationException

fun Mobile.offerAi() {
    promoting = true
    promoteAi()
}

fun Mobile.promoteAi() {
    if (!promoting || locked || base.length() == 0 || layers.stack.isNotEmpty()) return
    promoting = false
    val unread = runCatching { connections.read(profile) }.isFailure
    if (mirrored || unread || base.optBoolean("aiPromoHidden") || window.place.kind == "bot" || Seat(this).served().ready) return
    layers.dialog("あなただけのボットです") { layer -> Promo(this@promoteAi, layer) }
}

private suspend fun Mobile.agentsHere(): List<String> = try {
    send(native("agents_here", "values" to json("pcSecret" to pcSecret()))).strings("agents")
} catch (cancelled: CancellationException) { throw cancelled }
catch (_: Exception) { emptyList() }

@Composable
private fun Promo(m: Mobile, layer: DialogLayer) {
    var agents by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(Unit) {
        agents = m.agentsHere()
        val untouched = m.standard.isEmpty() && m.wanted.isEmpty() && m.base.obj("seats").obj("bots").length() == 0
        if (untouched) agents.firstOrNull()?.let { Seat(m).service(it) }
    }
    val picked = Seat(m).served().id
    val services = m.services()
    val offered = (agents + "local").mapNotNull { id -> services.firstOrNull { it.text("id") == id } }
    Line(gap = s(3)) {
        Icon("bot", size = s(8), tint = C.primary)
        Quiet("ボットがタスクの追加・管理・更新をしてくれます。", Modifier.weight(1f), Size.SM)
    }
    for (row in offered) {
        val id = row.text("id")
        PickRow("ai-promo-$id", m.called(row), picked == id, badge = row.text("badge"), mark = row.text("mark")) { Seat(m).service(id) }
    }
    Wrap(Modifier.fillMaxWidth(), end = true) {
        Btn("二度と表示しない", tag = "ai-promo-never") {
            m.act("hide_ai_promo", "on" to true)
            m.layers.close(layer)
        }
        Btn("キャンセル", tag = "ai-promo-cancel") { m.layers.close(layer) }
        Btn("botsを開く", "bot", fill = Fill.Primary, tag = "ai-promo-open") {
            m.layers.close(layer)
            m.openChat("")
            val seat = Seat(m, m.talk(m.base.text("mainBotId")))
            if (picked == "local" || picked in agents && seat.served().id != picked) seat.service(picked)
        }
    }
}
