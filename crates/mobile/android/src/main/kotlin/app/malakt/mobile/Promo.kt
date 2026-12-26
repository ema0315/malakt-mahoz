package app.malakt.mobile

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

fun Mobile.offerAi() {
    promoting = true
    promoteAi()
}

fun Mobile.promoteAi() {
    if (!promoting || locked || base.length() == 0 || layers.stack.isNotEmpty()) return
    promoting = false
    val unread = runCatching { connections.read(profile) }.isFailure
    if (mirrored || unread || base.optBoolean("aiPromoHidden") || window.place.kind == "bot" || Seat(this).served().ready) return
    layers.dialog(tr("あなただけのボットです")) { layer -> Promo(this@promoteAi, layer) }
}

fun Mobile.offerLook() {
    dressing = true
    showLook()
}

fun Mobile.showLook() {
    if (!dressing || promoting || locked || base.length() == 0 || layers.stack.isNotEmpty()) return
    dressing = false
    if (mirrored) return
    layers.dialog(tr("見た目を選びましょう"), 680.dp, bare = true) { layer -> FirstLook(this@showLook, layer) }
}

@Composable
private fun ColumnScope.FirstLook(m: Mobile, layer: DialogLayer) {
    var row by remember { mutableStateOf(JSONObject()) }
    LaunchedEffect(m.stamp) {
        try {
            val all = m.read(screen("settings", "q" to "")).rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }
            row = all.first { it.text("id") == "Themes" }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { m.fail(failure, tr("テーマを読めませんでした")) }
    }
    val scroll = rememberScrollState()
    Column(Modifier.weight(1f, fill = false).fadingBar(scroll).verticalScroll(scroll).padding(horizontal = s(4))) { Themes(m, row, saves = false) }
    Box(Modifier.padding(horizontal = s(4))) { Foot { Btn(tr("始める"), fill = Fill.Primary, tag = "first-look-done") { m.layers.close(layer) } } }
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
    DisposableEffect(Unit) { onDispose { m.scope.launch { m.showLook() } } }
    val picked = Seat(m).served().id
    val services = m.services()
    val offered = (agents + "local").mapNotNull { id -> services.firstOrNull { it.text("id") == id } }
    Line(gap = s(3)) {
        Icon("bot", size = s(8), tint = C.primary)
        Quiet(tr("ボットがタスクの追加・管理・更新をしてくれます。"), Modifier.weight(1f), Size.SM)
    }
    for (row in offered) {
        val id = row.text("id")
        PickRow("ai-promo-$id", m.called(row), picked == id, mark = Badged.of(row)) { Seat(m).service(id) }
    }
    Wrap(Modifier.fillMaxWidth(), end = true) {
        Btn(tr("二度と表示しない"), tag = "ai-promo-never") {
            m.act("hide_ai_promo", "on" to true)
            m.layers.close(layer)
        }
        Btn(tr("キャンセル"), tag = "ai-promo-cancel") { m.layers.close(layer) }
        Btn(tr("botsを開く"), "bot", fill = Fill.Primary, tag = "ai-promo-open") {
            m.layers.close(layer)
            m.openChat("")
            val seat = Seat(m, m.talk(m.base.text("mainBotId")))
            if (picked == "local" || picked in agents && seat.served().id != picked) seat.service(picked)
        }
    }
}
