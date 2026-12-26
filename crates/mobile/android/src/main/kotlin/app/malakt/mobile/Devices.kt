package app.malakt.mobile

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import org.json.JSONObject

private val parts get() = listOf("tasks" to tr("ワークスペースとタスク"), "bots" to "bot", "profile" to tr("タスクと bot"), "work" to tr("仕事一式"), "bot_details" to tr("bot と記憶・装飾"))
private val states get() = mapOf("needs_action" to tr("未着手"), "in_process" to tr("進行中"), "completed" to tr("完了"), "cancelled" to tr("中止"))
private val fields get() = mapOf(
    "title" to tr("タイトル"), "name" to tr("名前"), "description" to tr("説明"), "instructions" to tr("指示"), "memory" to tr("記憶"), "design" to tr("会話の装飾"), "due" to tr("期限"),
    "workspace" to tr("ワークスペース"), "parent" to tr("親"), "status" to tr("状態"), "start" to tr("開始日"), "priority" to tr("優先度"), "percent" to tr("進捗"), "parent_task" to tr("親タスク"),
    "links" to tr("副所属"), "categories" to tr("ラベル"), "urls" to tr("リンク"), "estimate" to tr("予想工数"), "time_basis" to tr("所要時間の基準"), "repeat" to tr("繰り返し"),
    "comment" to tr("コメント"), "task_ref" to tr("関連タスク"), "posted" to tr("作成時刻"), "comment_type" to tr("種類・返信先"), "pinned" to tr("ピン留め"), "resolved" to tr("解決済み"),
    "filename" to tr("添付名"), "bytes" to tr("添付内容"), "format" to tr("形式"), "body" to tr("本文"), "assets" to tr("素材"),
)

@Composable
fun Devices(m: Mobile, label: @Composable () -> Unit) {
    val sync = m.sync
    val idle = sync.phase.isEmpty() && sync.addresses.isEmpty()
    val profile = remember { m.profile }
    LaunchedEffect(m.profile) { if (m.profile != profile) sync.cancel() }
    val focus = remember { FocusRequester() }
    val lan = rememberLan()
    fun start() { sync.endpoint.trim().takeIf { it.isNotEmpty() }?.let { sync.start(it, false) } ?: focus.requestFocus() }
    @Composable fun Stop() = Btn(tr("中止", "button"), fill = Fill.Ghost, size = Big.S, tag = "peer-stop") { sync.cancel() }
    Stack(Modifier.fillMaxWidth().testTag("devices")) {
        Split(Modifier.fillMaxWidth(), label, {
            Plain(parts.first { it.first == sync.part }.second, tag = "peer-scope", tip = tr("同期する範囲"), enabled = idle, more = true, soft = true) { at ->
                m.layers.menu(at, parts.map { (id, name) -> Choice(name, checked = id == sync.part) { sync.part = id } }, Corner.TopRight)
            }
        }, below = s(1))
        when {
            idle -> Ends(s(2), { across ->
                Entry(sync.endpoint, { sync.endpoint = it }, across, tr("アドレス", "peer"), tag = "peer-address", small = true, focus = focus, action = ImeAction.Go, done = { lan(::start) })
            }) {
                Line {
                    Btn(tr("接続"), size = Big.S, tag = "peer-connect") { lan(::start) }
                    Plain(tr("待機", "listen"), tag = "peer-listen") { lan { sync.listen() } }
                }
            }
            sync.addresses.isNotEmpty() -> Wrap {
                for (host in sync.addresses) Plain(host, tag = "peer-host:$host") { sync.start("$host:0", true) }
                Stop()
            }
            sync.phase == "compare" -> Wrap {
                Quiet(tr("照合コード"))
                Txt(sync.code, Modifier.testTag("peer-code"), mono = true)
                Line(gap = s(1)) {
                    Stop()
                    Btn(tr("一致"), fill = Fill.Primary, size = Big.S, tag = "peer-approve") { sync.approve() }
                }
            }
            sync.phase == "check" -> {
                Quiet(tr("変更 {n} 件", "n" to sync.changes.size))
                sync.changes.forEachIndexed { index, change -> ChangeRow(sync, index, change) }
                Line(Modifier.fillMaxWidth(), s(1)) {
                    Push()
                    Stop()
                    Btn(tr("反映"), fill = Fill.Primary, size = Big.S, tag = "peer-apply", enabled = sync.changes.indices.none { sync.changes[it].optBoolean("conflict") && it !in sync.choices }) { sync.apply() }
                }
            }
            else -> Line(Modifier.fillMaxWidth()) {
                Stack(Modifier.weight(1f), s(.5f)) {
                    Quiet(sync.told)
                    if (sync.address.isNotEmpty()) SelectionContainer { Txt(sync.address, Modifier.testTag("peer-listening"), mono = true) }
                }
                Stop()
            }
        }
    }
}

private fun shown(field: String, value: String) = if (value.isEmpty()) tr("（なし）") else if (field == "status") states[value] ?: value else value

@Composable
private fun ChangeRow(sync: Sync, index: Int, change: JSONObject) = Wrap(gapY = s(1)) {
    val field = change.text("field")
    Stack(gap = s(.5f)) {
        Txt("${change.text("name")} · ${fields[field] ?: field}")
        Quiet("${shown(field, change.text("before"))} → ${shown(field, change.text("after"))}")
    }
    if (change.optBoolean("conflict")) Line(gap = s(1)) {
        Chip(tr("この端末"), sync.choices[index] == false, tag = "peer-mine:$index") { sync.choices[index] = false }
        Chip(tr("相手", "device"), sync.choices[index] == true, tag = "peer-other:$index") { sync.choices[index] = true }
    }
}
