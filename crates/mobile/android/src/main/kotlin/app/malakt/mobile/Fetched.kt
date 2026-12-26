package app.malakt.mobile

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.net.Uri
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

class Fetched(private val prefs: SharedPreferences) {
    private val woken = mutableSetOf<String>()
    private var changed by mutableIntStateOf(0)

    fun items(profile: String): List<JSONObject> {
        changed
        return JSONObject(prefs.getString("fetched.$profile", "{}")!!).rows("items")
    }

    fun wake(profile: String) {
        if (woken.add(profile) && items(profile).isNotEmpty()) run(profile, "restore")
    }

    fun run(profile: String, what: String, vararg entries: Pair<String, Any?>): Int {
        val said = JSONObject(Main.call("", json("fetched" to what, "items" to items(profile), *entries).toString()))
        prefs.edit().putString("fetched.$profile", json("items" to said.rows("items")).toString()).apply()
        changed++
        return said.optInt("made")
    }

    fun shown(profile: String, missing: List<Int>) = JSONObject(Main.call("", json("fetched" to "rows", "items" to items(profile), "missing" to missing).toString()))
}

private fun missing(context: Context, items: List<JSONObject>) = items.filter { item ->
    val place = item.text("place")
    place.isNotEmpty() && runCatching { context.contentResolver.openFileDescriptor(Uri.parse(place), "r")!!.close() }.isFailure
}.map { it.getInt("id") }

private fun open(context: Context, place: Uri) {
    val show = Intent(Intent.ACTION_VIEW).setDataAndType(place, context.contentResolver.getType(place))
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
    try { context.startActivity(show) } catch (_: ActivityNotFoundException) { error(tr("このファイルを開けるアプリがありません")) }
}

@Composable
fun FetchedButton(m: Mobile) {
    if (m.fetched.items(m.profile).isNotEmpty()) Btn(icon = "download", fill = Fill.Ghost, size = Big.S, tip = tr("ダウンロード"), tag = "downloads", place = { at ->
        m.layers.popup(at, Corner.TopRight) { FetchedList(m) }
    }) {}
}

@Composable
private fun FetchedList(m: Mobile) {
    val context = LocalContext.current
    val items = m.fetched.items(m.profile)
    val missing by produceState(emptyList<Int>(), items.map { it.text("place") }) { value = withContext(Dispatchers.IO) { missing(context, items) } }
    val shown = m.fetched.shown(m.profile, missing)
    Popover(Modifier.width(u(320)), corner = Round.md) {
        Line(Modifier.fillMaxWidth().padding(start = s(2)), s(1)) {
            Txt(tr("ダウンロード"), Modifier.weight(1f), color = C.popoverText, lines = 1)
            if (shown.optBoolean("clear")) Btn(icon = "list-x", fill = Fill.Ghost, size = Big.S, tip = tr("一覧を消去"), tag = "downloads-clear") { m.fetched.run(m.profile, "clear") }
            Btn(icon = "settings", fill = Fill.Ghost, size = Big.S, tip = tr("ダウンロードの設定"), tag = "downloads-settings") {
                m.layers.closeMenus()
                m.settings("Browser")
            }
        }
        val rows = shown.rows("rows")
        if (rows.isEmpty()) Quiet(tr("ダウンロードはまだありません。"), Modifier.padding(s(2)))
        for (row in rows) key(row.getInt("id")) {
            FetchedLine(m, row) {
                m.layers.closeMenus()
                m.attempt { open(context, Uri.parse(items.first { it.getInt("id") == row.getInt("id") }.text("place"))) }
            }
        }
    }
}

@Composable
private fun FetchedLine(m: Mobile, row: JSONObject, open: () -> Unit) {
    val id = row.getInt("id")
    val gone = row.optBoolean("gone")
    val running = row.optBoolean("running")
    val opens = row.optBoolean("open")
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val remove = { m.fetched.run(m.profile, "remove", "id" to id); Unit }
    val menu = {
        m.layers.menu(bounds, listOfNotNull(
            if (opens) Choice(tr("開く"), "external-link", run = open) else null,
            Choice(tr("リンクをコピー"), "link") { m.copy(row.text("url"), tr("コピーしました")) },
            if (running) null else Choice(kind = "line"),
            if (running) null else Choice(tr("一覧から削除"), "x", run = remove),
        ), Corner.Free)
    }
    Line(Modifier.fillMaxWidth().padding(end = s(1)), s(1)) {
        Line(
            Modifier.weight(1f).keep { bounds = it }.press("download:$id", row.text("name"), corner = Round.md, hold = menu) { if (opens) open() else menu() }
                .heightIn(min = 48.dp).padding(horizontal = s(2)),
            s(2.5f),
        ) {
            if (running) Spinner(rem(1)) else Icon(if (gone) "file-x" else "file-down", size = rem(1), tint = if (gone) C.mutedText else C.popoverText)
            Column(Modifier.weight(1f)) {
                Txt(row.text("name"), color = if (gone) C.mutedText else C.popoverText, lines = 1)
                if (row.text("detail").isNotEmpty()) Txt(row.text("detail"), size = Size.XS, color = if (row.optBoolean("failed")) C.danger else C.mutedText, lines = 1)
            }
        }
        if (!running) RemoveX(tr("一覧から削除"), "download-remove:$id", remove)
    }
}
