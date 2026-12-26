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

fun taking(what: String, vararg entries: Pair<String, Any?>) = json("take" to what, *entries)

fun Mobile.heardOffer() {
    val offer = far.optJSONObject("offer")
    val turn = offer?.optInt("turn") ?: 0
    if (turn > 0 && turn != offered && writes) {
        offered = turn
        takeSheet(turn, offer!!.text("name"))
    } else if (turn == 0 && !taker.busy) {
        offered = 0
        taker.layer?.let(layers::close)
        taker.layer = null
    }
    if (!far.optBoolean("open")) triedTaking = 0
    else if (far.optBoolean("taking") && taker.layer == null && !taker.busy && triedTaking != far.optInt("opened")) {
        triedTaking = far.optInt("opened")
        taker.finish()
    }
}

private fun Mobile.takeSheet(turn: Int, name: String) {
    taker.fault = ""
    taker.layer = layers.dialog(tr("スマホに移譲"), leave = { false }) { TakeSheet(taker, turn, name) }
}

private suspend fun Mobile.took(said: JSONObject) {
    val mirror = profile
    for (row in said.rows("connections")) {
        connections.write(row.text("name"), Connection(row.text("endpoint"), row.text("model"), row.text("token"), row.text("provider").ifEmpty { null }, row.text("nickname").ifEmpty { null }))
    }
    for (row in said.rows("secrets")) connections.keepSecret(row.text("name"), row.text("text"))
    passed(said)
    send(taking("done"), mirror)
}

class Taker(private val m: Mobile) {
    var layer: DialogLayer? = null
    var busy by mutableStateOf(false)
        private set
    var now by mutableStateOf(JSONObject())
        private set
    var fault by mutableStateOf("")

    suspend fun watch() {
        while (busy) {
            now = m.send(taking("look"))
            delay(200)
        }
    }

    private fun take(what: String, vararg entries: Pair<String, Any?>, failed: (String) -> Unit) {
        if (busy) return
        busy = true
        fault = ""
        now = JSONObject()
        val target = m.profile
        m.scope.launch {
            val failure = try {
                val said = m.hear(taking(what, *entries))
                if (said.text("profile").isNotEmpty() && target == m.profile && !m.locked) {
                    m.took(said)
                    layer = null
                }
                null
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { failure }
            finally { busy = false }
            if (failure == null) return@launch
            failed(failure.message ?: tr("移譲できませんでした"))
            if (!m.locked) m.heardOffer()
        }
    }

    fun start(turn: Int) = take("start", "turn" to turn, "secret" to m.pcSecret(), "lock" to m.lockEnabled) { fault = it }

    fun finish() = take("finish", "secret" to m.pcSecret()) { m.fail(it) }

    fun refuse() {
        layer?.let(m.layers::close)
        layer = null
        m.run { m.send(taking("refuse")) }
    }

    fun stop() {
        m.run { m.send(taking("stop")) }
    }
}

@Composable
private fun TakeSheet(taker: Taker, turn: Int, name: String) {
    Column(Modifier.fillMaxWidth().padding(vertical = s(6)).testTag("take-sheet"), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally) {
        Icon("smartphone", size = rem(3), tint = C.mutedText)
        Txt(name, Modifier.testTag("take-profile"), size = Size.LG, align = TextAlign.Center)
        if (taker.busy) {
            LaunchedEffect(taker) {
                try { taker.watch() }
                catch (cancelled: CancellationException) { throw cancelled }
                catch (failure: Exception) { taker.fault = failure.message ?: tr("移譲の進み具合を読めませんでした") }
            }
            Line {
                Spinner()
                Txt(when {
                    taker.now.isNull("got") -> tr("接続しています")
                    taker.now.optInt("got") < 100 -> tr("受信中 {got}%", "got" to taker.now.optInt("got"))
                    else -> tr("照合しています")
                }, Modifier.testTag("take-state"))
            }
            Btn(tr("中止", "button"), tag = "take-stop") { taker.stop() }
        } else {
            if (taker.fault.isNotEmpty()) Txt(taker.fault, Modifier.testTag("fault"), color = C.danger, align = TextAlign.Center)
            Txt(tr("このスマホに移譲しますか？"), align = TextAlign.Center)
            Line {
                Btn(tr("いいえ"), tag = "take-no") { taker.refuse() }
                Btn(tr("はい"), fill = Fill.Primary, tag = "take-yes") { taker.start(turn) }
            }
        }
    }
}
