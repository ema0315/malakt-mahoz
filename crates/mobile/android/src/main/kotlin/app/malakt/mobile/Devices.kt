package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import org.json.JSONObject

private val parts = listOf("tasks" to "ワークスペースとタスク", "bots" to "bot", "profile" to "タスクと bot", "work" to "仕事一式", "bot_details" to "bot と記憶・装飾")
private val states = mapOf("needs_action" to "未着手", "in_process" to "進行中", "completed" to "完了", "cancelled" to "中止")
private val fields = mapOf(
    "title" to "タイトル", "name" to "名前", "description" to "説明", "instructions" to "指示", "memory" to "記憶", "design" to "会話の装飾", "due" to "期限",
    "workspace" to "ワークスペース", "parent" to "親", "status" to "状態", "start" to "開始日", "priority" to "優先度", "percent" to "進捗", "parent_task" to "親タスク",
    "links" to "副所属", "categories" to "ラベル", "urls" to "リンク", "estimate" to "予想工数", "time_basis" to "所要時間の基準", "repeat" to "繰り返し",
    "comment" to "コメント", "task_ref" to "関連タスク", "posted" to "作成時刻", "comment_type" to "種類・返信先", "pinned" to "ピン留め", "resolved" to "解決済み",
    "filename" to "添付名", "bytes" to "添付内容", "format" to "形式", "body" to "本文", "assets" to "素材",
)

@Composable
fun Devices(m: Mobile, label: @Composable () -> Unit) {
    val sync = m.sync
    val idle = sync.phase.isEmpty() && sync.addresses.isEmpty()
    val profile = remember { m.profile }
    LaunchedEffect(m.profile) { if (m.profile != profile) sync.cancel() }
    val focus = remember { FocusRequester() }
    fun start() { sync.endpoint.trim().takeIf { it.isNotEmpty() }?.let { sync.start(it, false) } ?: focus.requestFocus() }
    @Composable fun Stop() = Btn("中止", fill = Fill.Ghost, size = Big.S, tag = "peer-stop") { sync.cancel() }
    Stack(Modifier.fillMaxWidth().testTag("devices")) {
        Split(Modifier.fillMaxWidth(), label, {
            Plain(parts.first { it.first == sync.part }.second, tag = "peer-scope", tip = "同期する範囲", enabled = idle, more = true, soft = true) { at ->
                m.layers.menu(at, parts.map { (id, name) -> Choice(name, checked = id == sync.part) { sync.part = id } }, Corner.TopRight)
            }
        }, below = s(1))
        when {
            idle -> Line(Modifier.fillMaxWidth()) {
                Entry(sync.endpoint, { sync.endpoint = it }, Modifier.weight(1f), "アドレス", tag = "peer-address", small = true, focus = focus, action = ImeAction.Go, done = ::start)
                Btn("接続", size = Big.S, tag = "peer-connect") { start() }
                Plain("待機", tag = "peer-listen") { sync.listen() }
            }
            sync.addresses.isNotEmpty() -> Wrap {
                for (host in sync.addresses) Plain(host, tag = "peer-host:$host") { sync.start("$host:0", true) }
                Stop()
            }
            sync.phase == "照合コードの確認" -> Wrap {
                Quiet("照合コード")
                Txt(sync.code, Modifier.testTag("peer-code"), mono = true)
                Line(gap = s(1)) {
                    Stop()
                    Btn("一致", fill = Fill.Primary, size = Big.S, tag = "peer-approve") { sync.approve() }
                }
            }
            sync.phase == "受信内容の確認" -> {
                Quiet("変更 ${sync.changes.size} 件")
                sync.changes.forEachIndexed { index, change -> ChangeRow(sync, index, change) }
                Line(Modifier.fillMaxWidth(), s(1)) {
                    Push()
                    Stop()
                    Btn("反映", fill = Fill.Primary, size = Big.S, tag = "peer-apply", enabled = sync.changes.indices.none { sync.changes[it].optBoolean("conflict") && it !in sync.choices }) { sync.apply() }
                }
            }
            else -> Line(Modifier.fillMaxWidth()) {
                Stack(Modifier.weight(1f), s(.5f)) {
                    Quiet(sync.phase)
                    if (sync.address.isNotEmpty()) SelectionContainer { Txt(sync.address, Modifier.testTag("peer-listening"), mono = true) }
                }
                Stop()
            }
        }
    }
}

private fun shown(field: String, value: String) = if (value.isEmpty()) "（なし）" else if (field == "status") states[value] ?: value else value

@Composable
private fun ChangeRow(sync: Sync, index: Int, change: JSONObject) = Wrap(gapY = s(1)) {
    val field = change.text("field")
    Stack(gap = s(.5f)) {
        Txt("${change.text("name")} · ${fields[field] ?: field}")
        Quiet("${shown(field, change.text("before"))} → ${shown(field, change.text("after"))}")
    }
    if (change.optBoolean("conflict")) Line(gap = s(1)) {
        Chip("この端末", sync.choices[index] == false, tag = "peer-mine:$index") { sync.choices[index] = false }
        Chip("相手", sync.choices[index] == true, tag = "peer-other:$index") { sync.choices[index] = true }
    }
}
