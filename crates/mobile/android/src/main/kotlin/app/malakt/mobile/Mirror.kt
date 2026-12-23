package app.malakt.mobile

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import org.json.JSONObject

fun far(what: String, vararg entries: Pair<String, Any?>) = json("far" to what, *entries)
fun mirrors(key: String) = key.startsWith("pc-")

val Mobile.mirrored get() = mirrors(profile)
val Mobile.pcUnguarded get() = mirrored && far.optBoolean("bare")
val Mobile.edits get() = !mirrored || far.optBoolean("can")

suspend fun Mobile.reach(key: String) {
    var news = send(far("open", "secret" to pcSecret(), "lock" to true), key)
    var left = 75
    fun waits() = if (news.optBoolean("bare")) news.text("why").isEmpty() else news.optLong("at") == 0L
    while (!news.optBoolean("open") && waits() && news.text("state") != "refused" && left-- > 0) {
        delay(200)
        news = send(far("info"), key)
    }
}

fun Mobile.dropMirror(key: String) = layers.confirm("この端末から外す", "「${profiles.text(key)}」をこの端末から外します。PC のデータは残ります。", "外す") {
    run {
        if (key == profile) change("data", profiles.text("data"))
        send(far("forget"), key)
        forgetProfile(key)
    }
}

fun Mobile.syncSheet(key: String) {
    val m = this
    layers.dialog("デバイス間同期") { layer -> MirrorSheet(m, key) { layers.close(layer) } }
}

private fun Mobile.mirrorTold(): Pair<String, String>? {
    if (!mirrored || far.length() == 0) return null
    val state = far.text("state")
    return when {
        state == "refused" -> "link-2-off" to "PC で登録が取り消されました"
        !far.optBoolean("open") && state == "opening" && far.text("why").isEmpty() -> null
        !far.optBoolean("open") -> "wifi-off" to if (far.text("when").isEmpty()) "未接続" else "${far.text("when")} 時点"
        far.optBoolean("edit") -> null
        else -> "eye" to "閲覧のみ"
    }
}

@Composable
fun MirrorChip(m: Mobile) {
    val told = m.mirrorTold()
    var last by remember { mutableStateOf(told) }
    if (told != null) last = told
    AnimatedVisibility(told != null, enter = fadeIn(), exit = fadeOut()) {
        val (icon, text) = last ?: return@AnimatedVisibility
        val shape = RoundedCornerShape(s(3.5f))
        Box(Modifier.fillMaxWidth().padding(top = s(1)), Alignment.Center) {
            Line(Modifier.rise(Rise.Mid, s(3.5f)).clip(shape).background(C.secondary).edge(1.dp, C.border, shape).height(s(7)).padding(horizontal = s(3)).testTag("mirror-chip"), s(1.5f)) {
                Icon(icon, size = rem(.875f), tint = C.mutedText)
                Txt(text, size = Size.XS, lines = 1)
            }
        }
    }
}

@Composable
fun NeedsLock(m: Mobile, modifier: Modifier = Modifier) {
    val activity = LocalContext.current as Main
    Column(modifier.testTag("needs-lock"), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally) {
        Icon("lock", size = rem(2.5f), tint = C.mutedText)
        Txt("アプリのロックをオンにする必要があります", align = TextAlign.Center)
        Btn("ロックをオンにする", "fingerprint-pattern", fill = Fill.Primary, tag = "lock-turn-on") { activity.authenticate(true) }
    }
}

@Composable
fun PcNeedsLock() {
    Column(Modifier.testTag("pc-needs-lock"), Arrangement.spacedBy(s(3)), Alignment.CenterHorizontally) {
        Icon("lock", size = rem(2.5f), tint = C.mutedText)
        Txt("PC のアプリのロックをオンにする必要があります", align = TextAlign.Center)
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
        catch (failure: Exception) { m.fail(failure.message ?: "PC のプロファイルを開けませんでした") }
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
            Quiet("このスマホでの名前", Modifier.weight(1f))
            AnimatedVisibility(saved, enter = fadeIn(), exit = fadeOut()) {
                Line(Modifier.testTag("mirror-saved"), s(1)) {
                    Icon("check", size = rem(.875f), tint = C.success)
                    Quiet("保存済み")
                }
            }
        }
        Entry(name, { name = it }, Modifier.fillMaxWidth(), tip = "このスマホでの名前", tag = "mirror-name", enabled = !synced, leave = save)
    }
    Split(label = { Txt("名前を PC と同期") }, control = {
        Toggle(synced, tip = "名前を PC と同期", tag = "mirror-sync") { put(name.ifBlank { info.text("theirs") }, it) }
    })
    Part()
    Split(label = { Txt("PC") }, control = { Quiet(info.text("pc"), Modifier.testTag("mirror-pc"), Size.SM, lines = 1) })
    Split(label = { Txt("権限") }, control = { Quiet(if (info.optBoolean("edit")) "編集" else "閲覧のみ", Modifier.testTag("mirror-access"), Size.SM, lines = 1) })
    Part()
    Plain("この端末から外す", "trash", tag = "mirror-drop") {
        close()
        m.dropMirror(key)
    }
}

@Composable
private fun Part() = Box(Modifier.fillMaxWidth().height(1.dp).background(C.border))
