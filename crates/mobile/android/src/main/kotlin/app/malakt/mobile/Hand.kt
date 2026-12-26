package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextAlign
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

fun passing(what: String, vararg entries: Pair<String, Any?>) = json("hand" to what, *entries)

fun Mobile.handSheet() {
    val hand = Handing(this)
    layers.dialog(tr("PC に移譲"), leave = { !hand.busy }) { layer -> HandSheet(this@handSheet, hand) { layers.close(layer) } }
}

fun Mobile.finishHand() {
    val target = profile
    run {
        try {
            val said = hear(passing("finish", "secret" to pcSecret()))
            if (target == profile && !locked) passed(said)
        } catch (failure: Exception) {
            if (finishing == target) finishing = ""
            throw failure
        }
    }
}

private class Handing(private val m: Mobile) {
    var pcs by mutableStateOf<List<JSONObject>?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var now by mutableStateOf(JSONObject())
        private set
    var fault by mutableStateOf("")
        private set

    suspend fun look() {
        pcs = m.send(passing("pcs")).rows("pcs")
    }

    suspend fun watch() {
        while (busy) {
            now = m.send(passing("look"))
            delay(200)
        }
    }

    fun start(pc: String) {
        if (busy) return
        busy = true
        fault = ""
        now = JSONObject()
        val target = m.profile
        m.scope.launch {
            try {
                val keys = m.connections.handed(target, m.services())
                val said = m.hear(passing("start", "to" to pc, "name" to m.profiles.text(target), "secret" to m.pcSecret(), "lock" to m.lockEnabled, "keys" to keys))
                if (target == m.profile && !m.locked) m.passed(said)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: tr("移譲できませんでした") }
            finally { busy = false }
        }
    }

    fun stop() {
        m.run { m.send(passing("stop")) }
    }
}

@Composable
private fun HandSheet(m: Mobile, hand: Handing, close: () -> Unit) {
    if (!m.lockEnabled) return NeedsLock(m, Modifier.fillMaxWidth().padding(vertical = s(6)))
    LaunchedEffect(hand) {
        try { hand.look() }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { m.fail(failure.message ?: tr("PC の一覧を読み込めませんでした")) }
    }
    val pcs = hand.pcs ?: return Box(Modifier.fillMaxWidth().padding(vertical = s(6)), Alignment.Center) { Spinner() }
    if (hand.busy) {
        LaunchedEffect(hand) {
            try { hand.watch() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { m.fail(failure.message ?: tr("移譲の進み具合を読めませんでした")) }
        }
        return Column(Modifier.fillMaxWidth().padding(vertical = s(8)).testTag("hand-busy"), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally) {
            Icon("monitor-up", size = rem(3), tint = C.mutedText)
            Txt(m.profiles.text(m.profile), size = Size.LG, align = TextAlign.Center)
            Line {
                Spinner()
                Txt(when {
                    hand.now.optBoolean("asking") -> tr("PC で「はい」を押してください")
                    hand.now.isNull("got") -> tr("接続しています")
                    hand.now.optInt("got") < 100 -> tr("送信中 {n}%", "n" to hand.now.optInt("got"))
                    else -> tr("照合しています")
                }, Modifier.testTag("hand-state"))
            }
            Btn(tr("中止", "button"), tag = "hand-stop") { hand.stop() }
        }
    }
    Stack(Modifier.fillMaxWidth()) {
        if (hand.fault.isNotEmpty()) Txt(hand.fault, Modifier.testTag("fault"), color = C.danger)
        for (pc in pcs) key(pc.text("id")) {
            Btn(pc.text("name"), "monitor", Modifier.fillMaxWidth(), tag = "hand-to:${pc.text("name")}") { hand.start(pc.text("id")) }
        }
        if (pcs.isEmpty()) Plain(tr("デバイス間同期"), "refresh-cw", tag = "hand-add") {
            close()
            m.addPc()
        }
    }
}
