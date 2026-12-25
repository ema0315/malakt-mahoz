package app.malakt.mobile

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState

fun Mobile.offerAi() {
    promoting = true
    promoteAi()
}

fun Mobile.promoteAi() {
    if (!promoting || locked || base.length() == 0 || layers.stack.isNotEmpty()) return
    promoting = false
    val unread = runCatching { connections.read(profile) }.isFailure
    if (mirrored || unread || base.optBoolean("aiPromoHidden") || window.place.kind == "bot" || Seat(this).served().ready) return
    layers.dialog("AI で楽々タスク管理") { layer -> Promo(this@promoteAi, layer) }
}

@Composable
private fun Promo(m: Mobile, layer: DialogLayer) {
    val hidden = m.base.optBoolean("aiPromoHidden")
    Line(gap = s(3)) {
        Icon("bot", size = s(8), tint = C.primary)
        Quiet("頼むだけで、AI がタスクの追加・整理・更新をします。", Modifier.weight(1f), Size.SM)
    }
    Line(
        Modifier.semantics { toggleableState = if (hidden) ToggleableState.On else ToggleableState.Off }
            .tap(tag = "ai-promo-never", label = "今後は表示しない") { m.act("hide_ai_promo", "on" to !hidden) },
    ) {
        Tick(hidden)
        Txt("今後は表示しない")
    }
    Wrap(Modifier.fillMaxWidth(), end = true) {
        Btn("キャンセル", tag = "ai-promo-cancel") { m.layers.close(layer) }
        Btn("ローカル AI を使う", "server", tag = "ai-promo-local") {
            m.layers.close(layer)
            Seat(m).service("local")
            m.openChat("")
            Seat(m, m.talk(m.base.text("mainBotId"))).service("local")
        }
        Btn("bots を開く", "bot", fill = Fill.Primary, tag = "ai-promo-open") {
            m.layers.close(layer)
            m.openChat("")
        }
    }
}
