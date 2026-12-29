package app.malakt.mobile

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp

@Composable
fun FeelBar(m: Mobile, modifier: Modifier = Modifier) {
    val feel = m.shell.optJSONObject("feel") ?: return
    var writing by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf(TextFieldValue("")) }
    val second = feel.optBoolean("second")
    Column(
        modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))
            .padding(start = s(3), end = s(3), bottom = 84.dp),
        Arrangement.spacedBy(s(1)),
    ) {
        if (writing) Field(note, { note = it }, Modifier.fillMaxWidth(), hint = tr("一言"), tag = "feel-note")
        Cluster(Modifier.fillMaxWidth()) {
            for (side in listOf(false, true)) {
                Btn(if (side) "2" else "1", fill = if (second == side) Fill.Primary else Fill.Ghost, size = Big.S, tag = if (side) "feel-2" else "feel-1") {
                    m.act("feel_show", "second" to side)
                }
            }
            Txt(feel.text("name"), Modifier.weight(1f).padding(start = s(2)))
            Btn(icon = "pencil", fill = Fill.Ghost, size = Big.S, tip = tr("一言"), tag = "feel-write") { writing = !writing }
            Btn(tr("こっち"), size = Big.S, tag = "feel-pick") { m.act("feel_pick", "note" to note.text) }
            Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("閉じる"), tag = "feel-close") { m.act("feel_close") }
        }
    }
}
