package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

@Composable
fun OnlineSetting(m: Mobile, row: JSONObject) {
    if (row.text("look") == "github") key(m.profile) { GithubSetting(m, row) } else WatchSetting(m, row)
}

@Composable
private fun GithubSetting(m: Mobile, row: JSONObject) {
    val github = m.github
    val account = github.saved
    val choices = row.rows("choices")
    val place = row.text("value").ifEmpty { row.text("usual").takeIf { account == null }.orEmpty() }.ifEmpty { "phone" }
    Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(s(2))) {
        if (choices.isNotEmpty()) Central(choices.firstOrNull { it.text("id") == place }?.text("name").orEmpty(), Modifier.widthIn(max = CONTROL), "menu:${row.text("id")}", row.text("name")) { at ->
            m.layers.menu(at, choices.map { choice -> Choice(choice.text("name"), checked = choice.text("id") == place) { m.put(row, choice.text("id")) } })
        }
        if (place != "phone") key(place) { PcAccount(m) }
        else if (account != null) Line(gap = s(1)) {
            Icon("github", Modifier.padding(end = s(1)), s(4), C.mutedText)
            Txt("@${account.model}", Modifier.weight(1f, false).widthIn(max = CONTROL).testTag("github-account"), lines = 1)
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.S, tip = tr("接続を削除"), tag = "github-remove") {
                m.layers.confirm(tr("GitHub の接続を削除"), tr("この端末からサインアウトします。"), tr("削除")) { m.attempt { github.forget() } }
            }
        }
        else if (github.waiting) Line(gap = s(1)) {
            if (github.code.isEmpty()) Btn(tr("サインイン中"), size = Big.S, tag = "github-waiting", busy = true) {}
            else {
                Txt(github.code, Modifier.padding(end = s(1)).testTag("github-code"), mono = true, lines = 1)
                Btn(icon = "copy", fill = Fill.Ghost, size = Big.S, tip = tr("コードをコピー"), tag = "github-copy") { github.copy() }
                Btn(icon = "external-link", fill = Fill.Ghost, size = Big.S, tip = tr("ページを開く"), tag = "github-open") { github.open() }
            }
            Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("キャンセル"), tag = "github-cancel") { github.cancel() }
        }
        else Plain(tr("GitHub で続ける"), tag = "github-in", wraps = true) { github.signIn() }
    }
}

@Composable
private fun PcAccount(m: Mobile) {
    var text by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(true) }
    var turn by remember { mutableIntStateOf(0) }
    LaunchedEffect(turn) {
        busy = true
        text = try { m.send(native("gh", "command" to "account", "values" to json("pcSecret" to m.pcSecret()))).text("text") }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { failure.message.orEmpty() }
        busy = false
    }
    Line(gap = s(1)) {
        Icon("github", Modifier.padding(end = s(1)), s(4), C.mutedText)
        Txt(text, Modifier.weight(1f, false).widthIn(max = CONTROL).testTag("github-account"), lines = 2)
        Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = tr("gh から読み直す"), tag = "github-read", busy = busy) { turn++ }
    }
}

@Composable
fun AccountSetting(m: Mobile, row: JSONObject) = Line(gap = s(1)) {
    Icon("github", Modifier.padding(end = s(1)), s(4), C.mutedText)
    Txt(row.text("text"), Modifier.weight(1f, false).widthIn(max = CONTROL).testTag("github-account"), lines = 1)
    Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = tr("gh から読み直す"), tag = "github-read", busy = row.optBoolean("busy")) { m.put(row, "") }
}

@Composable
private fun WatchSetting(m: Mobile, row: JSONObject) {
    val on = row.text("value") == "true"
    Line(gap = s(1)) {
        if (on) Btn(icon = "play", fill = Fill.Ghost, size = Big.S, tip = tr("今すぐチェック"), tag = "watch-now", busy = m.checking) { m.check(true) }
        OnOff(on, row.text("name"), "switch:${row.text("id")}") { m.put(row, it) }
    }
}
