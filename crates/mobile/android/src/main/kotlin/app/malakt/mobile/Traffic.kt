package app.malakt.mobile

import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.BiasAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

class Delayed(val n: Int, val origin: String, val text: String, val answer: (String) -> Unit)

fun sends(text: String) = runCatching { JSONObject(text).text("name") == "fetch" }.getOrDefault(false)

class Traffic(private val m: Mobile, private val artifact: String) {
    private val profile = m.profile
    private val far = m.mirrored
    var told by mutableStateOf<JSONObject?>(null)
        private set
    val log = mutableStateListOf<JSONObject>()
    val waits = mutableStateListOf<Delayed>()
    val hosts get() = told?.rows("hosts").orEmpty()
    val certs get() = told?.rows("certs").orEmpty()
    val shown get() = log.isNotEmpty() || hosts.isNotEmpty()
    val busy get() = log.any { it.optBoolean("busy") }

    fun named(cert: String) = certs.firstOrNull { it.text("id") == cert }?.text("name") ?: tr("証明書なし")
    private fun kept(cert: String) = "cert.$profile.$cert"
    private suspend fun ask(command: String, vararg more: Pair<String, Any?>) =
        m.send(native("page_net", "command" to command, "artifact" to artifact, *more), profile)

    suspend fun look() {
        told = ask("look")
    }

    suspend fun hear(text: String, answer: (String) -> Unit) = go(null, text, answer)

    private suspend fun go(at: Int?, text: String, answer: (String) -> Unit) {
        val said = ask("ask", "text" to text)
        val row = said.optJSONObject("row") ?: return answer(said.text("script"))
        val n = at ?: log.size
        if (at == null) log.add(row) else log[n] = row
        val origin = said.text("origin")
        if (origin.isNotEmpty()) {
            waits.add(Delayed(n, origin, text, answer))
            return
        }
        if (said.has("script")) return answer(said.text("script"))
        val cert = said.text("cert")
        val password = if (cert.isEmpty() || far) null else m.connections.secret(kept(cert))
        val done = ask("fetch", "text" to text, "password" to password)
        log[n] = done.obj("row")
        answer(done.text("script"))
    }

    fun decide(origin: String, allowed: Boolean, cert: String, only: String? = null) = m.run {
        told = ask("decide", "origin" to origin, "allowed" to allowed, "cert" to cert.ifEmpty { null }, "only" to only)
        val ready = waits.filter { it.origin == origin }
        waits.removeAll(ready)
        for (wait in ready) m.run { go(wait.n, wait.text, wait.answer) }
    }

    fun forget(origin: String) = m.run { told = ask("forget", "origin" to origin) }

    suspend fun add(uri: Uri, password: String): String = m.staged(uri) { file ->
        val id = ask("add_cert", "path" to file.absolutePath, "password" to password).text("id")
        if (!far) m.connections.keepSecret(kept(id), password)
        look()
        id
    }

    fun remove(cert: String) = m.run {
        ask("remove_cert", "cert" to cert)
        if (!far) m.connections.keepSecret(kept(cert), null)
        look()
    }
}

@Composable
fun TrafficButton(m: Mobile, traffic: Traffic) {
    if (!traffic.shown) return
    val count = traffic.log.size
    Box {
        Btn(icon = "arrow-up-down", fill = Fill.Ghost, size = Big.S, tip = if (count == 0) tr("通信") else tr("通信 {count} 件", "count" to count), tag = "open-net") {
            m.layers.dialog(tr("通信"), u(560)) { Panel(m, traffic) }
        }
        if (traffic.busy) Moving(Modifier.align(Alignment.BottomCenter).padding(bottom = 3.dp))
    }
}

@Composable
private fun Moving(modifier: Modifier) {
    val at = if (Look.still) 0f else {
        val moved by rememberInfiniteTransition(label = "").animateFloat(-1f, 1f, infiniteRepeatable(tween(1_100, easing = LinearEasing)), label = "")
        moved
    }
    Box(modifier.width(s(4)).height(2.dp).clip(CircleShape).background(C.muted).testTag("net-busy")) {
        Box(Modifier.align(BiasAlignment(at, 0f)).fillMaxHeight().fillMaxWidth(.4f).background(C.primary))
    }
}

@Composable
private fun CertButton(m: Mobile, traffic: Traffic, chosen: String, tag: String, add: () -> Unit, pick: (String) -> Unit) =
    Btn(traffic.named(chosen), "file-key", Modifier.widthIn(max = u(180)), fill = Fill.Ghost, size = Big.S, tip = tr("クライアント証明書"), tag = tag, enabled = m.writes, place = { at ->
        val rows = traffic.certs.map { cert -> Choice(cert.text("name"), checked = cert.text("id") == chosen) { pick(cert.text("id")) } }
        m.layers.menu(at, listOf(Choice(tr("証明書なし"), checked = chosen.isEmpty()) { pick("") }) + rows + Choice(kind = "line") {} + Choice(tr("p12 を追加"), "plus", run = add))
    }) {}

@Composable
private fun picker(done: (Uri) -> Unit): () -> Unit {
    val pick = rememberLauncherForActivityResult(OpenDocument()) { if (it != null) done(it) }
    return { pick.launch(arrayOf("*/*")) }
}

@Composable
private fun Adding(m: Mobile, traffic: Traffic, file: Uri, close: () -> Unit, done: (String) -> Unit) {
    val context = LocalContext.current
    val name = remember(file) {
        context.contentResolver.query(file, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
            ?: file.lastPathSegment.orEmpty()
    }
    var password by remember(file) { mutableStateOf("") }
    var fault by remember(file) { mutableStateOf("") }
    var busy by remember(file) { mutableStateOf(false) }
    Stack(Modifier.fillMaxWidth().testTag("net-adding"), s(1)) {
        Line(Modifier.fillMaxWidth()) {
            Icon("file-key", size = s(4), tint = C.mutedText)
            Txt(name, Modifier.weight(1f), lines = 1)
            RemoveX(tr("やめる", "cancel"), "net-cert-cancel", close)
        }
        Line(Modifier.fillMaxWidth()) {
            Entry(password, { password = it }, Modifier.weight(1f), hint = tr("パスワード"), tag = "net-cert-password", secret = true, small = true, enabled = !busy)
            Btn(tr("追加"), fill = Fill.Primary, size = Big.S, tag = "net-cert-add", busy = busy) {
                busy = true
                m.run {
                    try { done(traffic.add(file, password)) }
                    catch (cancelled: CancellationException) { throw cancelled }
                    catch (failure: Exception) { fault = failure.message ?: tr("追加できませんでした") }
                    finally { busy = false }
                }
            }
        }
        if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("net-cert-error"), Size.XS, C.danger)
    }
}

@Composable
fun AskBar(m: Mobile, traffic: Traffic, origin: String) = key(origin) {
    var cert by remember { mutableStateOf("") }
    var file by remember { mutableStateOf<Uri?>(null) }
    val pick = picker { file = it }
    Stack(Modifier.fillMaxWidth().background(C.secondary).bottomLine().padding(s(3), s(1.5f)).testTag("net-ask"), s(1)) {
        Line(Modifier.fillMaxWidth()) {
            Icon("globe-lock", size = s(4))
            Txt(tr("{origin} と通信", "origin" to origin), Modifier.weight(1f))
        }
        file?.let { chosen ->
            Adding(m, traffic, chosen, { file = null }) {
                cert = it
                file = null
            }
        }
        Wrap(Modifier.fillMaxWidth(), end = true) {
            if (file == null) CertButton(m, traffic, cert, "net-ask-cert", pick) { cert = it }
            Btn(tr("許可"), fill = Fill.Primary, size = Big.S, tag = "net-ask-allow", enabled = m.writes) { traffic.decide(origin, true, cert) }
            Btn(tr("拒否"), fill = Fill.Ghost, size = Big.S, tag = "net-ask-deny", enabled = m.writes) { traffic.decide(origin, false, "") }
        }
    }
}

@Composable
private fun Panel(m: Mobile, traffic: Traffic) {
    val scroll = rememberScrollState()
    var file by remember { mutableStateOf<Uri?>(null) }
    val pick = picker { file = it }
    val card = Modifier.fillMaxWidth().panel(C.secondary, null, Round.md)
    Stack(Modifier.fillMaxWidth().heightIn(max = u(480)).fadingBar(scroll).verticalScroll(scroll).testTag("net")) {
        Quiet(tr("送り先"))
        for (host in traffic.hosts) key(host.text("id")) {
            val origin = host.text("id")
            val open = host.optBoolean("allowed")
            Stack(card.padding(s(2), s(1)), 0.dp) {
                Line(Modifier.fillMaxWidth()) {
                    Txt(origin, Modifier.weight(1f))
                    if (m.writes) RemoveX(tr("許可を取り消す"), "net-forget:$origin") { traffic.forget(origin) }
                }
                Wrap(Modifier.fillMaxWidth(), end = true) {
                    CertButton(m, traffic, host.text("cert"), "net-cert:$origin", pick) { traffic.decide(origin, open, it, "cert") }
                    Btn(
                        if (open) tr("許可", "state") else tr("拒否", "state"), fill = Fill.Ghost, size = Big.S, tint = if (open) null else C.danger,
                        tip = if (open) tr("拒否にする") else tr("許可にする"), tag = "net-state:$origin", enabled = m.writes,
                    ) { traffic.decide(origin, !open, host.text("cert"), "allowed") }
                }
            }
        }
        Line(Modifier.fillMaxWidth()) {
            Quiet(tr("証明書"), Modifier.weight(1f))
            Btn(icon = "plus", fill = Fill.Ghost, size = Big.S, tip = tr("p12 を追加"), tag = "net-cert-pick", enabled = m.writes, run = pick)
        }
        file?.let { chosen -> Adding(m, traffic, chosen, { file = null }) { file = null } }
        for (cert in traffic.certs) key(cert.text("id")) {
            Line(card.padding(s(2), s(1))) {
                Icon("file-key", size = s(4), tint = C.mutedText)
                Txt(cert.text("name"), Modifier.weight(1f), lines = 1)
                if (m.writes) RemoveX(tr("証明書を外す"), "net-cert-remove:${cert.text("name")}") { traffic.remove(cert.text("id")) }
            }
        }
        Quiet(tr("記録"))
        for (n in traffic.log.indices.reversed()) key(n) { Sent(traffic.log[n], n) }
    }
}

@Composable
private fun Sent(row: JSONObject, n: Int) {
    var open by remember { mutableStateOf(false) }
    val url = row.text("url")
    Stack(
        Modifier.fillMaxWidth().press("net-sent:$n", "${row.text("method")} $url ${row.text("state")}", base = C.secondary, active = C.secondaryHover, corner = Round.md) { open = !open }
            .padding(s(2), s(1)),
        0.dp,
    ) {
        Line(Modifier.fillMaxWidth()) {
            Txt(row.text("time"), size = Size.XS, color = C.mutedText, mono = true)
            Txt(row.text("method"), size = Size.XS, mono = true)
            Txt(url, Modifier.weight(1f), lines = 1)
            if (row.text("cert").isNotEmpty()) Icon("file-key", size = rem(.875f), tint = C.mutedText)
            Txt(row.text("state"), size = Size.XS, color = if (row.optBoolean("bad")) C.danger else C.mutedText, mono = true)
        }
        Unfold(open) { Stack(Modifier.fillMaxWidth().padding(top = s(.5f)), s(.5f)) {
            val lines = listOf(url) + listOfNotNull(row.text("cert").ifEmpty { null }?.let { tr("証明書: {name}", "name" to it) }) + row.strings("heads")
            for (line in lines) Txt(line, size = Size.XS, mono = true)
            if (row.text("body").isNotEmpty()) Txt(row.text("body"), Modifier.fillMaxWidth().panel(C.background, null, Round.md).padding(s(1)), Size.XS, mono = true)
            if (row.text("fault").isNotEmpty()) Txt(row.text("fault"), size = Size.XS, color = C.danger, mono = true)
        } }
    }
}
