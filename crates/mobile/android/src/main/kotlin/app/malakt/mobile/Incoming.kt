package app.malakt.mobile

import android.app.Notification
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.provider.Settings
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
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
    override fun onListenerConnected() {
        current = this
        heard?.invoke(activeNotifications.map(::read))
    }

    override fun onListenerDisconnected() { if (current === this) current = null }

    override fun onNotificationPosted(entry: StatusBarNotification) { heard?.invoke(listOf(read(entry))) }

    override fun onDestroy() {
        if (current === this) current = null
        super.onDestroy()
    }

    companion object {
        @Volatile private var current: NotificationReader? = null
        @Volatile var heard: ((List<JSONObject>) -> Unit)? = null

        fun allowed(context: Context): Boolean =
            Settings.Secure.getString(context.contentResolver, "enabled_notification_listeners").orEmpty().split(':')
                .any { ComponentName.unflattenFromString(it)?.packageName == context.packageName }

        fun present(): List<JSONObject> = current?.activeNotifications.orEmpty().map(::read)

        private fun read(entry: StatusBarNotification): JSONObject {
            val told = entry.notification.extras
            return json(
                "source" to "os", "app" to entry.packageName, "title" to told.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty(),
                "body" to told.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty(),
            )
        }
    }
}

fun Mobile.hear(items: List<JSONObject>) {
    if (locked || items.isEmpty()) return
    val target = profile
    run {
        val caught = items.count { item ->
            if (locked || profile != target) return@count false
            val told = send(native("incoming", "command" to "capture", "values" to item), target)
            told.optBoolean("changed") || told.optBoolean("missed")
        }
        if (caught > 0) load()
    }
}

fun Mobile.hear(host: String, said: String) {
    val told = runCatching { JSONObject(said.removePrefix("notice:")) }.getOrNull() ?: return
    if (said.startsWith("notice:")) hear(listOf(json("source" to "browser", "app" to host, "title" to told.text("title"), "body" to told.text("body"))))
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
        if (on && !allowed) Btn(tr("通知へのアクセスを許可"), size = Big.S, tag = "catch-allow") {
            m.attempt { context.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
        }
        OnOff(on, row.text("name"), "switch:${row.text("id")}") { m.put(row, it) }
    }
}

@Composable
fun Caught(m: Mobile) {
    val rows = view(m, screen("caught"))?.rows("rows") ?: return
    if (rows.isEmpty()) return Quiet(tr("通知はありません。"), size = Size.SM)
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
            .press("caught:$id", "${row.text("app")} ${row.text("title")}", row.optBoolean("held"), active = C.muted) { m.answerNotice(id) }
            .padding(start = s(3), end = s(1)).padding(vertical = s(1.5f)),
        Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
    ) {
        Stack(Modifier.weight(1f), s(.5f)) {
            Line(Modifier.fillMaxWidth()) {
                Txt(row.text("app"), Modifier.weight(1f), lines = 1)
                Txt(row.text("time"), size = Size.XS, color = C.mutedText, mono = true, lines = 1)
            }
            Quiet(words, lines = 1)
            if (row.text("rule").isNotEmpty()) Box(Modifier.widthIn(max = u(160)).clip(CircleShape).background(tone.copy(alpha = .15f)).padding(horizontal = s(2))) {
                Txt(row.text("rule"), size = Size.XS, color = tone, lines = 1)
            }
        }
        if (row.optBoolean("held")) RemoveX(tr("一覧から消す"), "caught-remove:$id") { m.incoming("dismiss", id) }
        else if (row.text("rule").isEmpty()) Btn(icon = "plus", fill = Fill.Ghost, size = Big.XS, tip = tr("この通知元でルールを追加"), tag = "caught-rule:$id") { m.incoming("rule", id) }
    }
}
