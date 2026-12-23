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
    val github = m.github
    var token by remember { mutableStateOf("") }
    var rows by remember { mutableStateOf(emptyList<JSONObject>()) }
    var busy by remember { mutableStateOf(false) }
    val blur = LocalFocusManager.current
    val check = { given: Map<String, String>, fresh: Boolean ->
        if (!busy) {
            busy = true
            val target = m.profile
            m.run {
                try {
                    val done = m.send(native("job", "command" to "github", "values" to given), target)
                    if (m.locked || m.profile != target) return@run
                    if (fresh) {
                        github.keep(json("account" to done.text("account"), "secret" to given.getValue("github")), target)
                        token = ""
                        blur.clearFocus()
                    }
                    rows = done.rows("rows")
                    m.say(done.text("message"))
                } finally { busy = false }
            }
        }
    }
    val account = github.saved
    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(s(2))) {
        if (account != null) Line(gap = s(1)) {
            Icon("github", Modifier.padding(end = s(1)), s(4), C.mutedText)
            Txt("@${account.model}", Modifier.weight(1f, false).widthIn(max = CONTROL).testTag("github-account"), lines = 1)
            Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = "今すぐ確認", tag = "github-check", busy = busy) { check(github.values(), false) }
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = "接続を削除", tag = "github-remove") {
                m.layers.confirm("GitHub の接続を削除", "保存したアクセストークンを消します。元に戻せません。", "削除") {
                    m.attempt {
                        github.forget()
                        rows = emptyList()
                    }
                }
            }
        }
        else if (github.waiting) Line(gap = s(1)) {
            if (github.code.isEmpty()) Btn("サインイン中", size = Big.S, tag = "github-waiting", busy = true) {}
            else {
                Txt(github.code, Modifier.padding(end = s(1)).testTag("github-code"), mono = true, lines = 1)
                Btn(icon = "copy", fill = Fill.Ghost, size = Big.S, tip = "コードをコピー", tag = "github-copy") { github.copy() }
                Btn(icon = "external-link", fill = Fill.Ghost, size = Big.S, tip = "ページを開く", tag = "github-open") { github.open() }
            }
            Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = "キャンセル", tag = "github-cancel") { github.cancel() }
        }
        else Plain("GitHub で続ける", tag = "github-in") { github.signIn() }
        if (account == null && !github.waiting) Line(Modifier.widthIn(max = CONTROL), s(1)) {
            val save = { if (token.isNotBlank()) check(mapOf("github" to token.trim()), true) }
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
fun AccountSetting(m: Mobile, row: JSONObject) = Line(gap = s(1)) {
    Icon("github", Modifier.padding(end = s(1)), s(4), C.mutedText)
    Txt(row.text("text"), Modifier.weight(1f, false).widthIn(max = CONTROL).testTag("github-account"), lines = 1)
    Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = "gh から読み直す", tag = "github-read") { m.put(row, "") }
}

@Composable
private fun WatchSetting(m: Mobile, row: JSONObject) {
    val on = row.text("value") == "true"
    Line(gap = s(1)) {
        if (on) Btn(icon = "play", fill = Fill.Ghost, size = Big.S, tip = "今すぐチェック", tag = "watch-now", busy = m.checking) { m.check(true) }
        OnOff(on, row.text("name"), "switch:${row.text("id")}") { m.put(row, it) }
    }
}
