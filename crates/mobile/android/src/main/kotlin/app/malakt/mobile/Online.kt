package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import org.json.JSONObject

@Composable
fun OnlineSetting(m: Mobile, row: JSONObject) {
    if (row.text("look") == "github") key(m.profile) { GithubSetting(m) } else WatchSetting(m, row)
}

@Composable
private fun GithubSetting(m: Mobile) {
    val github = m.github
    val account = github.saved
    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(s(2))) {
        if (account != null) Line(gap = s(1)) {
            Icon("github", Modifier.padding(end = s(1)), s(4), C.mutedText)
            Txt("@${account.model}", Modifier.weight(1f, false).widthIn(max = CONTROL).testTag("github-account"), lines = 1)
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = "接続を削除", tag = "github-remove") {
                m.layers.confirm("GitHub の接続を削除", "この端末からサインアウトします。", "削除") { m.attempt { github.forget() } }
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
