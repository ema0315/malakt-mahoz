package app.malakt.mobile

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.withInfiniteAnimationFrameNanos
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import org.json.JSONObject

fun far(what: String, vararg entries: Pair<String, Any?>) = json("far" to what, *entries)
fun mirrors(key: String) = key.startsWith("pc-")

val Mobile.mirrored get() = mirrors(profile)
val Mobile.pcUnguarded get() = mirrored && far.optBoolean("bare")
val Mobile.edits get() = !mirrored || far.optBoolean("can")
val Mobile.writes get() = !mirrored || far.optBoolean("edit")
val Mobile.signal get() = far.text("signal").ifEmpty { "offline" }

suspend fun Mobile.reach(key: String) {
    var news = send(far("open", "secret" to pcSecret(), "lock" to true), key)
    var left = 75
    fun waits() = if (news.optBoolean("bare")) news.text("why").isEmpty() else news.optLong("at") == 0L
    while (!news.optBoolean("open") && waits() && news.text("state") != "refused" && left-- > 0) {
        delay(200)
        news = send(if (news.text("state") == "closed") far("open", "secret" to pcSecret(), "lock" to true) else far("info"), key)
    }
}

fun Mobile.dropMirror(key: String) = layers.confirm(tr("この端末から外す"), tr("「{name}」をこの端末から外します。PC のデータは残ります。", "name" to profiles.text(key)), tr("外す")) {
    run {
        if (key == profile) goHome()
        if (Cookies.separate(key)) Cookies.erase(key)
        send(far("forget"), key)
        forgetProfile(key)
    }
}

fun Mobile.syncSheet(key: String) {
    val m = this
    layers.dialog(tr("デバイス間同期")) { layer -> MirrorSheet(m, key) { layers.close(layer) } }
}

fun Mobile.syncNow() {
    if (signal == "updating") return
    run {
        if (send(far("sync", "secret" to pcSecret())).optBoolean("open")) load()
    }
}

class Tie(val signal: String, val told: String, val account: String)

fun Mobile.tie(space: JSONObject): Tie? {
    if (space.isNull("synced")) return null
    val account = space.text("account")
    val state = if (mirrored) far.obj("ties").obj(account) else JSONObject()
    val fault = accounts.faults[account] ?: state.text("error")
    val (signal, told) = when {
        space.optBoolean("orphan") -> "offline" to tr("連携のアカウントがありません")
        mirrored && !far.optBoolean("open") -> "offline" to tr("オフライン")
        account in accounts.running || state.optBoolean("syncing") -> "updating" to tr("更新中")
        fault.isNotEmpty() -> "offline" to fault
        else -> "online" to tr("オンライン")
    }
    return Tie(signal, "${space.text("synced")}　$told", if (space.optBoolean("orphan")) "" else account)
}

private const val TURN = 900f

private fun settling(from: Float, by: Float, span: Float, x: Float): Float {
    val speed = 360f * span / TURN
    return from + speed * (x - 2 * x * x + x * x * x) + by * (3 * x * x - 2 * x * x * x)
}

@Composable
fun SyncMark(signal: String, size: Dp, modifier: Modifier = Modifier, tint: Color = ink()) {
    val spins = signal == "updating"
    val settle = Look.data.optInt("settle")
    var angle by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(spins) {
        if (Look.still || !spins && angle == 0f) return@LaunchedEffect
        val from = angle
        val start = withFrameNanos { it }
        fun since(now: Long) = (now - start) / 1e6f
        if (spins) while (true) withInfiniteAnimationFrameNanos { angle = (from + since(it) / TURN * 360f) % 360f }
        val least = 240f * settle / TURN / 2
        val by = generateSequence(180f - from % 180f) { it + 180f }.first { it >= least }
        do {
            val x = withFrameNanos { (since(it) / settle).coerceAtMost(1f) }
            angle = settling(from, by, settle.toFloat(), x)
        } while (x < 1f)
        angle = 0f
    }
    val off by animateFloatAsState(if (signal == "offline" && angle == 0f) 1f else 0f, tween(Look.span(150)), label = "")
    val done = signal == "synced"
    val check by animateFloatAsState(if (done) 1f else 0f, tween(Look.span(if (done) 200 else 300), if (done) Look.span(settle) else 0), label = "")
    Box(modifier.size(size).graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)) {
        if (off < 1f) Icon("refresh-cw", Modifier.rotate(angle).alpha(1f - off), size, tint)
        if (off > 0f) Icon("refresh-cw-off", Modifier.alpha(off), size, tint)
        if (check > 0f) Canvas(Modifier.fillMaxSize()) {
            val wide = this.size.minDimension
            drawCircle(Color.Black, wide * .34f * check, Offset(wide * .76f, wide * .76f), blendMode = BlendMode.DstOut)
            val tick = Path().apply {
                moveTo(wide * .57f, wide * .77f)
                lineTo(wide * .71f, wide * .91f)
                lineTo(wide * .95f, wide * .62f)
            }
            drawPath(tick, tint, check, Stroke(wide * .11f, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}

@Composable
fun finished(signal: String, failed: Boolean = false): String {
    var ran by remember { mutableStateOf(false) }
    var done by remember { mutableStateOf(false) }
    LaunchedEffect(signal) {
        done = ran && !failed && signal == "online"
        ran = signal == "updating"
        if (done) {
            delay(Look.data.optLong("settle") + Look.data.optLong("check"))
            done = false
        }
    }
    return if (done && signal == "online") "synced" else signal
}

@Composable
fun SyncButton(m: Mobile) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val told = m.far.text("told").ifEmpty { tr("オフライン") }
    LaunchedEffect(m.nudges) { if (m.nudges > 0) m.layers.tip(told, bounds) }
    Box(Modifier.keep { bounds = it }, Alignment.Center) {
        Btn(fill = Fill.Ghost, size = Big.S, tip = told, tag = "sync-now") { m.syncNow() }
        SyncMark(m.signal, grip(rem(Big.S.icon)))
    }
}

@Composable
fun SpaceMark(m: Mobile, space: JSONObject) {
    val tie = m.tie(space) ?: return
    var bounds by remember { mutableStateOf(Rect.Zero) }
    Box(
        Modifier.size(TOUCH).keep { bounds = it }.press("space-sync:${space.text("id")}", tie.told, active = C.pressed, corner = Round.md, hold = { m.layers.tip(tie.told, bounds) }, more = "") {
            m.layers.tip(tie.told, bounds)
            if (m.edits && tie.account.isNotEmpty()) m.accounts.sync(tie.account)
        },
        Alignment.Center,
    ) { SyncMark(finished(tie.signal), grip(s(3.5f)), tint = C.mutedText) }
}

@Composable
fun NeedsLock(m: Mobile, modifier: Modifier = Modifier) {
    val activity = LocalContext.current as Main
    Column(modifier.testTag("needs-lock"), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally) {
        Icon("lock", size = rem(2.5f), tint = C.mutedText)
        Txt(tr("アプリのロックをオンにする必要があります"), align = TextAlign.Center)
        Btn(tr("ロックをオンにする"), "fingerprint-pattern", fill = Fill.Primary, tag = "lock-turn-on") { activity.authenticate(true) }
    }
}

@Composable
fun PcNeedsLock() {
    Column(Modifier.testTag("pc-needs-lock"), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally) {
        Icon("lock", size = rem(2.5f), tint = C.mutedText)
        Txt(tr("PC のアプリのロックをオンにする必要があります"), align = TextAlign.Center)
    }
}

@Composable
private fun MirrorSheet(m: Mobile, key: String, close: () -> Unit) {
    var info by remember { mutableStateOf(JSONObject()) }
    var name by remember { mutableStateOf("") }
    var saves by remember { mutableIntStateOf(0) }
    var saved by remember { mutableStateOf(false) }
    LaunchedEffect(saves) {
        if (saves == 0) return@LaunchedEffect
        saved = true
        delay(2000)
        saved = false
    }
    LaunchedEffect(m.stamp) {
        try {
            val next = m.send(far("info"), key)
            if (name == info.text("name")) name = next.text("name")
            info = next
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { m.fail(failure.message ?: tr("PC のプロファイルを開けませんでした")) }
    }
    val put = { own: String, sync: Boolean ->
        m.run {
            info = m.send(far("name", "own" to own, "sync" to sync), key)
            name = info.text("name")
            m.nameProfile(key, name)
            if (!sync) saves++
        }
        Unit
    }
    val synced = info.optBoolean("sync")
    val save = { if (!synced && name.isNotBlank() && name.trim() != info.text("name")) put(name.trim(), false) }
    val last by rememberUpdatedState(save)
    DisposableEffect(Unit) { onDispose { last() } }
    Stack(Modifier.fillMaxWidth(), s(1)) {
        Line(Modifier.fillMaxWidth()) {
            Quiet(tr("このスマホでの名前"), Modifier.weight(1f))
            AnimatedVisibility(saved, enter = fadeIn(), exit = fadeOut()) {
                Line(Modifier.testTag("mirror-saved"), s(1)) {
                    Icon("check", size = rem(.875f), tint = C.success)
                    Quiet(tr("保存済み"))
                }
            }
        }
        Entry(name, { name = it }, Modifier.fillMaxWidth(), tip = tr("このスマホでの名前"), tag = "mirror-name", enabled = !synced, leave = save)
    }
    Split(label = { Txt(tr("名前を PC と同期")) }, control = {
        Toggle(synced, tip = tr("名前を PC と同期"), tag = "mirror-sync") { put(name.ifBlank { info.text("theirs") }, it) }
    })
    Part()
    Split(label = { Txt("PC") }, control = { Quiet(info.text("pc"), Modifier.testTag("mirror-pc"), Size.SM, lines = 1) })
    Split(label = { Txt(tr("権限")) }, control = { Quiet(if (info.optBoolean("edit")) tr("編集") else tr("閲覧のみ"), Modifier.testTag("mirror-access"), Size.SM, lines = 1) })
    Part()
    Plain(tr("この端末から外す"), "trash", tag = "mirror-drop") {
        close()
        m.dropMirror(key)
    }
}

@Composable
private fun Part() = Box(Modifier.fillMaxWidth().height(1.dp).background(C.border))
