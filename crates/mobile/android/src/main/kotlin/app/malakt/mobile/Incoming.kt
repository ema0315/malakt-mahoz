package app.malakt.mobile

import android.app.Notification
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.provider.Settings
import android.service.notification.NotificationListenerService
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import org.json.JSONObject

class NotificationReader : NotificationListenerService() {
    override fun onListenerConnected() { current = this }

    override fun onListenerDisconnected() { if (current === this) current = null }

    override fun onDestroy() {
        if (current === this) current = null
        super.onDestroy()
    }

    companion object {
        @Volatile private var current: NotificationReader? = null

        val ready get() = current != null

        fun allowed(context: Context): Boolean =
            Settings.Secure.getString(context.contentResolver, "enabled_notification_listeners").orEmpty().split(':')
                .any { ComponentName.unflattenFromString(it)?.packageName == context.packageName }

        fun load(): List<JSONObject> {
            val reader = current ?: error("通知へのアクセスを許可してください")
            return reader.activeNotifications.map { entry ->
                val told = entry.notification.extras
                json(
                    "source" to "os", "app" to entry.packageName, "title" to told.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty(),
                    "body" to told.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty(),
                )
            }
        }
    }
}

suspend fun Mobile.capture(values: JSONObject, target: String = profile): Boolean =
    send(native("incoming", "command" to "capture", "values" to values), target).optBoolean("changed")

suspend fun Mobile.readNotices(): Int {
    val target = profile
    var count = 0
    for (item in NotificationReader.load()) {
        if (locked || profile != target) return count
        if (capture(item, target)) count++
    }
    return count
}

private fun Mobile.incoming(command: String, id: String, then: (JSONObject) -> Unit = {}) = run {
    then(send(native("incoming", "command" to command, "values" to json("id" to id))))
    load()
}

private fun Mobile.answerNotice(id: String) = incoming("draft", id) { told ->
    val bot = told.text("bot")
    val key = "chat:$bot"
    drafts[key] = listOf(drafts[key], told.text("message")).filter { it.isNotEmpty() }.joinToString("\n")
    layers.clear()
    openChat(bot)
}

@Composable
fun CatchOs(m: Mobile, row: JSONObject) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val on = row.text("value") == "true"
    var allowed by remember { mutableStateOf(NotificationReader.allowed(context)) }
    LaunchedEffect(owner) { owner.repeatOnLifecycle(Lifecycle.State.RESUMED) { allowed = NotificationReader.allowed(context) } }
    Wrap(gap = s(1), end = true) {
        if (on && !allowed) Btn("通知へのアクセスを許可", size = Big.S, tag = "catch-allow") {
            m.attempt { context.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
        }
        if (on) Btn(icon = "clipboard-paste", fill = Fill.Ghost, size = Big.S, tip = "通知を貼り付け", tag = "catch-paste") {
            m.layers.dialog("通知を貼り付け") { layer -> PastedNotice(m, layer) }
        }
        if (on && allowed) Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = "OS の通知を取得", tag = "catch-own") {
            m.run {
                m.say("${m.readNotices()} 件の通知を取り込みました。")
                m.load()
            }
        }
        OnOff(on, row.text("name"), "switch:${row.text("id")}") { m.put(row, it) }
    }
}

@Composable
private fun PastedNotice(m: Mobile, layer: DialogLayer) {
    var app by remember { mutableStateOf("") }
    var title by remember { mutableStateOf("") }
    var words by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    Stack(Modifier.fillMaxWidth(), s(3)) {
        Part("通知元") { Entry(app, { app = it }, Modifier.fillMaxWidth(), tip = "通知元", tag = "notice-app") }
        Part("件名") { Entry(title, { title = it }, Modifier.fillMaxWidth(), tip = "件名", tag = "notice-title") }
        Part("本文") { Entry(words, { words = it }, Modifier.fillMaxWidth(), tip = "本文", tag = "notice-body", lines = 4) }
    }
    Foot {
        Btn("取り込む", fill = Fill.Primary, tag = "notice-capture", enabled = app.isNotEmpty() && (title + words).isNotBlank(), busy = busy) {
            busy = true
            m.run {
                try {
                    if (!m.capture(json("source" to "os", "app" to app, "title" to title, "body" to words))) {
                        m.say("合うルールがないか、取り込み済みです。")
                        return@run
                    }
                    m.layers.close(layer)
                    m.say("通知を取り込みました。")
                    m.load()
                } finally { busy = false }
            }
        }
    }
}

@Composable
fun Caught(m: Mobile) {
    val rows = view(m, screen("caught"))?.rows("rows") ?: return
    if (rows.isEmpty()) return Quiet("通知はありません。", size = Size.SM)
    Column(Modifier.fillMaxWidth().panel(Color.Transparent, C.border, Round.md)) {
        rows.forEachIndexed { index, row -> key(row.text("id")) { CaughtRow(m, row, index == 0) } }
    }
}

@Composable
private fun CaughtRow(m: Mobile, row: JSONObject, first: Boolean) {
    val id = row.text("id")
    val tone = if (row.optBoolean("failed")) C.danger else C.success
    val words = listOf(row.text("title"), row.text("body")).filter { it.isNotEmpty() }.joinToString(" ").replace('\n', ' ')
    Row(
        Modifier.fillMaxWidth().then(if (first) Modifier else Modifier.topLine())
            .press("caught:$id", "${row.text("app")} ${row.text("title")}", active = C.muted) { m.answerNotice(id) }
            .padding(start = s(3), end = s(1)).padding(vertical = s(1.5f)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Stack(Modifier.weight(1f), s(.5f)) {
            Line(Modifier.fillMaxWidth()) {
                Txt(row.text("app"), Modifier.weight(1f), lines = 1)
                Txt(row.text("time"), size = Size.XS, color = C.mutedText, mono = true, lines = 1)
            }
            Quiet(words, lines = 1)
            Box(Modifier.widthIn(max = u(160)).clip(CircleShape).background(tone.copy(alpha = .15f)).padding(horizontal = s(2))) {
                Txt(row.text("rule"), size = Size.XS, color = tone, lines = 1)
            }
        }
        RemoveX("一覧から消す", "caught-remove:$id") { m.incoming("dismiss", id) }
    }
}
