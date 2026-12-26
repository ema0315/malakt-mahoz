package app.malakt.mobile

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.ui.Modifier

private val signs = "abcdefghijklmnopqrstuvwxyz0123456789,./[];-=".map(Char::toString)

fun Mobile.keys() {
    val m = this
    layers.dialog(tr("キー操作")) {
        Stack(Modifier.fillMaxWidth(), s(1)) {
            for (name in defaultKeys.keys) Line(Modifier.fillMaxWidth()) {
                Txt(tr(name), Modifier.weight(1f), lines = 1)
                Btn("Ctrl ${m.keyText(name).uppercase()}", size = Big.S, tip = tr("「{name}」のキー", "name" to tr(name)), tag = "shortcut:$name", place = { at ->
                    val taken = defaultKeys.keys.filter { it != name }.map(m::keyText).toSet()
                    m.layers.menu(at, signs.filter { it !in taken }.map { sign -> Choice("Ctrl ${sign.uppercase()}", checked = sign == m.keyText(name)) { m.bind(name, sign) } })
                }) {}
            }
        }
        if (m.shortcuts.length() > 0) Foot { Btn(tr("すべて標準に戻す"), "rotate-ccw", fill = Fill.Ghost, size = Big.S, tag = "shortcut-reset") { m.bind("", "") } }
    }
}
