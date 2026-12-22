package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import org.json.JSONObject

@Composable
fun OnlineSetting(m: Mobile, row: JSONObject) {
    if (row.text("look") == "github") key(m.profile) { GithubSetting(m) } else WatchSetting(m, row)
}

@Composable
private fun GithubSetting(m: Mobile) {
    val key = "github.${m.profile}"
    var kept by remember { mutableStateOf(runCatching { m.connections.read(key) }.getOrNull()) }
    var token by remember { mutableStateOf("") }
    var rows by remember { mutableStateOf(emptyList<JSONObject>()) }
    var busy by remember { mutableStateOf(false) }
    val blur = LocalFocusManager.current
    val check = { secret: String, fresh: Boolean ->
        if (!busy) {
            busy = true
            val target = m.profile
            m.run {
                try {
                    val done = m.send(native("job", "command" to "github", "values" to json("github" to secret)), target)
                    if (m.locked || m.profile != target) return@run
                    if (fresh) {
                        val next = Connection("https://api.github.com", done.text("account"), secret)
                        m.connections.write("github.$target", next)
                        kept = next
                        token = ""
                        blur.clearFocus()
                    }
                    rows = done.rows("rows")
                    m.say(done.text("message"))
                } finally { busy = false }
            }
        }
    }
    val account = kept
    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(s(2))) {
        if (account != null) Line(gap = s(1)) {
            Icon("github", Modifier.padding(end = s(1)), s(4), C.mutedText)
            Txt("@${account.model}", Modifier.weight(1f, false).widthIn(max = CONTROL).testTag("github-account"), lines = 1)
            Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = "今すぐ確認", tag = "github-check", busy = busy) { check(account.token, false) }
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = "接続を削除", tag = "github-remove") {
                m.layers.confirm("GitHub の接続を削除", "保存したアクセストークンを消します。元に戻せません。", "削除") {
                    m.attempt {
                        m.connections.write(key, null)
                        kept = null
                        rows = emptyList()
                    }
                }
            }
        }
        else Line(Modifier.widthIn(max = CONTROL), s(1)) {
            val save = { if (token.isNotBlank()) check(token.trim(), true) }
            Entry(token, { token = it }, Modifier.weight(1f), "アクセストークン", tag = "github-token", small = true, secret = true, done = save)
            Btn(icon = "check", fill = Fill.Primary, size = Big.S, tip = "確認して保存", tag = "github-save", enabled = token.isNotBlank(), busy = busy, run = save)
        }
        for (row in rows) Column(Modifier.fillMaxWidth()) {
            Quiet(row.text("repo"), lines = 1)
            Txt(row.text("name"))
        }
    }
}

@Composable
private fun WatchSetting(m: Mobile, row: JSONObject) {
    val on = row.text("value") == "true"
    var busy by remember { mutableStateOf(false) }
    Line(gap = s(1)) {
        if (on) Btn(icon = "play", fill = Fill.Ghost, size = Big.S, tip = "今すぐチェック", tag = "watch-now", busy = busy) {
            busy = true
            m.run {
                try { if (m.job("watch", m.profile)) BackgroundWork.record(m.getApplication(), m.profile, "watch", true) } finally { busy = false }
            }
        }
        OnOff(on, row.text("name"), "switch:${row.text("id")}") { m.put(row, it) }
    }
}
