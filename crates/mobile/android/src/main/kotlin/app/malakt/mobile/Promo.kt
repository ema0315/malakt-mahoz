package app.malakt.mobile

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier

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

@Composable
private fun Promo(m: Mobile, layer: DialogLayer) {
    val picked = Seat(m).served().id == "local"
    Line(gap = s(3)) {
        Icon("bot", size = s(8), tint = C.primary)
        Quiet("ボットがタスクの追加・管理・更新をしてくれます。", Modifier.weight(1f), Size.SM)
    }
    m.services().firstOrNull { it.text("id") == "local" }?.let { local ->
        PickRow("ai-promo-local", m.called(local), picked, badge = local.text("badge"), mark = local.text("mark")) { Seat(m).service("local") }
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
            if (picked) Seat(m, m.talk(m.base.text("mainBotId"))).service("local")
        }
    }
}
