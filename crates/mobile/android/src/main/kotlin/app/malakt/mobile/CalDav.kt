package app.malakt.mobile

import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

private class Service(val id: String, val name: String, val icon: String) {
    val login get() = id in setOf("fastmail", "nextcloud", "caldav")
    val project get() = id in setOf("redmine", "backlog")
    val slack get() = id == "slack"
    val server get() = project || id == "nextcloud" || id == "caldav"
    val what get() = mapOf("notion" to tr("データベース", "several"), "clickup" to tr("リスト", "several"), "slack" to tr("リスト", "several"), "redmine" to tr("プロジェクト", "several"), "backlog" to tr("プロジェクト", "several"))[id] ?: tr("カレンダー", "several")
    val secret get() = if (login) tr("パスワード") else if (project) tr("API キー") else tr("トークン")
    val host get() = mapOf("nextcloud" to "cloud.example.com", "redmine" to "redmine.example.com", "backlog" to "example.backlog.jp")[id] ?: "caldav.example.com"
    val userHint get() = if (id == "fastmail") tr("メールアドレス") else tr("必須")
    val secretHint get() = mapOf(
        "fastmail" to tr("アプリパスワード"), "notion" to tr("インテグレーションのシークレット（ntn_…）"), "clickup" to tr("個人用 API トークン（pk_…）"),
        "redmine" to tr("個人設定の API アクセスキー"), "backlog" to tr("個人設定の「API」で発行したキー"),
    )[id] ?: tr("必須")
}

private val services get() = listOf(
    Service("fastmail", "Fastmail", "mail"), Service("nextcloud", "Nextcloud", "cloud"), Service("caldav", tr("その他の CalDAV アカウント"), "server"),
    Service("notion", "Notion", "book"), Service("redmine", "Redmine", "bug"), Service("backlog", "Backlog", "layers"),
    Service("clickup", "ClickUp", "check-check"), Service("slack", "Slack", "message-square"),
)

private fun whole(text: String) = text.trim().let { if (it.isEmpty() || "://" in it) it else "https://$it" }

private val clock = DateTimeFormatter.ofPattern("yyyy/MM/dd HH:mm")

class Accounts(private val m: Mobile) {
    private val profile = m.profile
    private val prefix = "caldav.$profile."
    private val again = mutableMapOf<String, Boolean>()
    val running = mutableStateListOf<String>()
    val faults = mutableStateMapOf<String, String>()
    var fault by mutableStateOf("")
        private set

    suspend fun send(command: String, vararg values: Pair<String, String>) = m.send(native("caldav", "command" to command, "values" to json(*values)), profile)

    private suspend fun reach(command: String, account: JSONObject, token: String) =
        send(command, "id" to account.text("id"), "endpoint" to account.text("endpoint"), "model" to account.text("model"), "token" to token)

    private fun find(told: JSONObject, id: String) = told.rows("accounts").firstOrNull { it.text("id") == id }

    private fun token(account: JSONObject): String {
        if (m.mirrored) return ""
        val kept = m.connections.read(prefix + account.text("id"))
        check(kept != null && kept.endpoint == account.text("server") && kept.model == account.text("binding") && kept.token.isNotEmpty()) { tr("パスワードかトークンを入力し直してください") }
        return kept.token
    }

    private fun keep(account: JSONObject, token: String, far: Boolean) =
        if (far) Unit else m.connections.write(prefix + account.text("id"), Connection(account.text("server"), account.text("binding"), token))

    private fun change(about: (String) -> String, block: suspend () -> Unit) {
        m.run {
            fault = ""
            try { block() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = about(failure.message.orEmpty()) }
        }
    }

    fun link(account: JSONObject, calendar: JSONObject, to: Pair<String, String>) = change({ tr("「{name}」をつなげませんでした。{why}", "name" to calendar.text("name"), "why" to it) }) {
        send("link", "id" to account.text("id"), "calendar" to calendar.text("id"), to)
        m.load()
        if (to.second.isNotEmpty()) sync(account.text("id"))
    }

    fun remove(account: JSONObject) = change({ tr("アカウントを外せませんでした。{why}", "why" to it) }) {
        val id = account.text("id")
        send("remove", "id" to id)
        again.remove(id)
        faults.remove(id)
        m.load()
        change({ it }) { m.connections.write(prefix + id, null) }
    }

    fun hears(before: JSONObject, now: JSONObject) {
        for (id in faults.keys.toList()) {
            val state = now.optJSONObject(id) ?: continue
            if (state.toString() != before.obj(id).toString() && !state.optBoolean("syncing") && state.text("error").isEmpty()) faults.remove(id)
        }
    }

    fun sync(id: String, refresh: Boolean = false) {
        again[id] = refresh || again[id] == true
        if (id in running) return
        running += id
        m.scope.launch {
            while (!m.locked) {
                val fault = meet(id, again.remove(id) ?: break)
                if (fault.isEmpty()) faults.remove(id) else faults[id] = fault
            }
            again.remove(id)
            running -= id
        }
    }

    private suspend fun meet(id: String, refresh: Boolean): String = try {
        val account = find(send("list"), id)
        val fault = if (account == null) "" else {
            val token = token(account)
            val fresh = if (refresh) find(reach("refresh", account, token), id) else account
            if (refresh) m.load()
            if (fresh?.rows("calendars").orEmpty().any { !it.isNull("workspace") }) reach("sync", account, token).text("fault") else ""
        }
        m.load()
        fault
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (failure: Exception) { failure.message ?: tr("同期できませんでした") }

    suspend fun discover(provider: String, endpoint: String, user: String, token: String) =
        send("discover", "provider" to provider, "endpoint" to endpoint, "model" to user, "token" to token).obj("found")

    suspend fun add(found: JSONObject, chosen: List<String>, name: String, token: String) {
        val far = m.mirrored
        val reply = try { send("add", "found" to "$found", "chosen" to "${wrap(chosen)}", "name" to name, "token" to if (far) token else "") }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { error(tr("アカウントを保存できませんでした。{why}", "why" to failure.message.orEmpty())) }
        val id = reply.text("added")
        try { keep(checkNotNull(find(reply, id)), token, far) }
        catch (failure: Exception) {
            val more = runCatching { send("remove", "id" to id) }.exceptionOrNull() ?: throw failure
            error(tr("{first}（追加したアカウントも外せませんでした。{why}）", "first" to failure.message.orEmpty(), "why" to more.message.orEmpty()))
        }
        fault = if (found.rows("calendars").isEmpty()) tr("このアカウントには、タスクを入れられるカレンダーがありません") else ""
        m.load()
        if (chosen.isNotEmpty()) sync(id)
    }

    suspend fun reenter(account: JSONObject, token: String) {
        val far = m.mirrored
        reach("refresh", account, token)
        keep(account, token, far)
        m.load()
        sync(account.text("id"))
    }
}

@Composable
fun CalDav(m: Mobile) {
    val accounts = m.accounts
    val told = view(m, native("caldav", "command" to "list")) ?: return
    Stack(Modifier.fillMaxWidth().testTag("caldav"), s(1)) {
        for (account in told.rows("accounts")) key(account.text("id")) {
            AccountRow(m, accounts, account)
            for (row in account.rows("calendars")) key(row.text("id")) { CalendarRow(m, accounts, told.rows("workspaces"), account, row) }
        }
        Plain(tr("連携を追加"), "plus", tag = "caldav-add") {
            val form = Adding()
            m.layers.dialog(tr("連携を追加")) { layer -> AddAccount(m, layer, form) }
        }
        if (accounts.fault.isNotEmpty()) Txt(accounts.fault, Modifier.testTag("fault"), Size.XS, C.danger)
    }
}

@Composable
private fun AccountRow(m: Mobile, accounts: Accounts, account: JSONObject) {
    val id = account.text("id")
    val name = account.text("name")
    val state = account.obj("state")
    val runs = id in accounts.running || state.optBoolean("syncing")
    val fault = (accounts.faults[id] ?: state.text("error").ifEmpty { null }).takeIf { !runs }
    val at = account.rows("calendars").filter { !it.isNull("synced") }.maxOfOrNull { it.optLong("synced") }
    Stack(Modifier.fillMaxWidth(), 0.dp) {
        Line(Modifier.fillMaxWidth().heightIn(min = TOUCH)) {
            Icon(services.firstOrNull { it.name == account.text("service") }?.icon ?: "server", size = s(4), tint = C.mutedText)
            Txt(name, Modifier.weight(1f), Size.BASE, lines = 1)
            if (fault != null) {
                Btn(icon = "key-round", fill = Fill.Ghost, size = Big.XS, tip = tr("認証情報を変更"), tag = "caldav-key:$id") {
                    m.layers.dialog(name) { layer -> Reenter(m, layer, accounts, account) }
                }
            }
            Box(contentAlignment = Alignment.Center) {
                Btn(fill = Fill.Ghost, size = Big.XS, tip = tr("今すぐ同期"), tag = "caldav-sync:$id", enabled = !runs) { accounts.sync(id, true) }
                val signal = if (runs) "updating" else if (state.optBoolean("offline")) "offline" else "online"
                SyncMark(finished(signal, fault != null), grip(rem(Big.XS.icon)))
            }
            Btn(icon = "trash", fill = Fill.Ghost, size = Big.XS, tip = tr("アカウントを外す"), tag = "caldav-remove:$id") {
                m.layers.dialog(tr("アカウントを外す")) { layer ->
                    Quiet(tr("「{name}」を本当に外していいですか？", "name" to name), size = Size.SM)
                    Foot {
                        Btn(tr("キャンセル"), fill = Fill.Ghost) { m.layers.close(layer) }
                        Btn(tr("アカウントを外す"), fill = Fill.Danger, tag = "confirm") {
                            m.layers.close(layer)
                            accounts.remove(account)
                        }
                    }
                }
            }
        }
        val under = Modifier.padding(start = s(6), bottom = s(1))
        if (fault != null) Quiet(fault, under)
        else {
            val said = if (runs) tr("同期中…") else at?.let { tr("{time} に同期", "time" to Instant.ofEpochMilli(it).atZone(ZoneId.systemDefault()).format(clock)) }
            if (said != null) Crossfade(said, animationSpec = tween(Look.span(200)), label = "") { Quiet(it, under, Size.SM) }
        }
    }
}

@Composable
private fun CalendarRow(m: Mobile, accounts: Accounts, spaces: List<JSONObject>, account: JSONObject, row: JSONObject) {
    val id = row.text("id")
    val name = row.text("name")
    val current = row.text("workspace")
    val on = current.isNotEmpty()
    val link = { to: Pair<String, String> -> accounts.link(account, row, to) }
    Stack(Modifier.fillMaxWidth(), 0.dp) {
        Line(Modifier.fillMaxWidth().heightIn(min = u(32)).padding(start = s(6))) {
            Check(on, tip = name, tag = "caldav-on:$id") { link(if (on) "workspace" to "" else "own" to "again") }
            Txt(name, Modifier.weight(1f), Size.BASE, lines = 1)
            if (row.optBoolean("read")) Lock()
        }
        if (on) {
            val shown = spaces.firstOrNull { it.text("id") == current }?.text("name").orEmpty()
            Plain(shown, "chevron-down", Modifier.padding(start = s(12), bottom = s(1)), "caldav-link:$id", "${tr("{name} のワークスペース", "name" to name)} $shown", wide = true) { at ->
                m.layers.menu(at, listOf(Choice(tr("接続しない")) { link("workspace" to "") }, Choice(tr("新しいワークスペース")) { link("own" to "new") }, Choice(kind = "line")) + spaces.map { space ->
                    val mine = space.text("id") == current
                    Choice(space.text("name"), checked = mine, enabled = mine || !space.optBoolean("taken")) { link("workspace" to space.text("id")) }
                })
            }
        }
    }
}

@Composable
private fun Lock() = Icon("lock", Modifier.semantics { contentDescription = tr("読み取りのみ") }, s(4), C.mutedText)

@Composable
private fun Labelled(name: String, content: @Composable () -> Unit) = Line(Modifier.fillMaxWidth(), s(3)) {
    Quiet(name, Modifier.width(u(96)), Size.SM)
    Box(Modifier.weight(1f)) { content() }
}

@Composable
private fun Reenter(m: Mobile, layer: Layer, accounts: Accounts, account: JSONObject) {
    val scope = rememberCoroutineScope()
    var token by remember { mutableStateOf("") }
    var fault by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    fun save() {
        if (busy || token.isEmpty()) return
        busy = true
        scope.launch {
            try {
                accounts.reenter(account, token)
                m.layers.close(layer)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: tr("保存できませんでした") }
            finally { busy = false }
        }
    }
    layer.Holds(token.isNotEmpty())
    Stack(Modifier.fillMaxWidth(), s(3)) {
        Entry(token, { token = it }, Modifier.fillMaxWidth(), tr("パスワード・トークン"), tag = "caldav-token", secret = true, enabled = !busy, action = ImeAction.Go, done = ::save)
        if (fault.isNotEmpty()) Txt(fault, Modifier.testTag("fault"), Size.XS, C.danger)
        Foot {
            Btn(tr("キャンセル"), fill = Fill.Ghost, tag = "caldav-cancel", enabled = !busy) { m.layers.close(layer) }
            Btn(tr("保存"), fill = Fill.Primary, tag = "caldav-save", enabled = token.isNotEmpty(), busy = busy) { save() }
        }
    }
}

private class Adding {
    var service by mutableStateOf<Service?>(null)
    var found by mutableStateOf<JSONObject?>(null)
    var off by mutableStateOf(emptySet<Int>())
    var syncs by mutableStateOf(true)
    var host by mutableStateOf("")
    var user by mutableStateOf("")
    var secret by mutableStateOf("")
    var name by mutableStateOf("")
    var place by mutableStateOf("")
    var listed by mutableStateOf(false)
    var file by mutableStateOf<Uri?>(null)
    var fault by mutableStateOf("")
    var busy by mutableStateOf(false)

    val typed get() = found != null || busy || file != null || place.isNotEmpty() || listOf(host, user, secret, name).any { it.isNotEmpty() }

    fun work(m: Mobile, block: suspend () -> Unit) {
        if (busy || m.locked) return
        busy = true
        fault = ""
        m.scope.launch {
            try { block() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: tr("接続できませんでした") }
            finally { busy = false }
        }
    }
}

@Composable
private fun AddAccount(m: Mobile, layer: DialogLayer, form: Adding) {
    val service = form.service
    layer.Holds(service != null && form.typed)
    if (service != null) return Stack(Modifier.fillMaxWidth(), s(3)) {
        val found = form.found
        if (found == null) AccountForm(m, layer, form, service) else Places(m, layer, form, service.what, found)
        if (form.fault.isNotEmpty()) Txt(form.fault, Modifier.testTag("caldav-fault"), color = C.danger)
    }
    Stack(Modifier.fillMaxWidth(), s(1)) {
        for (row in services) {
            val choose = {
                layer.title = row.name
                form.syncs = true
                form.service = row
            }
            Line(Modifier.fillMaxWidth().heightIn(min = u(40)).press("caldav-pick:${row.id}", row.name, corner = Round.md, run = choose).padding(horizontal = s(3)), s(3)) {
                Icon(row.icon, size = rem(1), tint = C.mutedText)
                Txt(row.name, Modifier.weight(1f), color = C.secondaryText)
                Icon("chevron-right", size = rem(1), tint = C.mutedText)
            }
            if (row.id == "caldav") Box(Modifier.fillMaxWidth().padding(vertical = s(1)).height(1.dp).background(C.border))
        }
    }
}

@Composable
private fun Places(m: Mobile, layer: Layer, form: Adding, what: String, found: JSONObject) {
    val rows = found.rows("calendars")
    val scroll = rememberScrollState()
    Quiet(tr("同期する{what}", "what" to what), size = Size.SM)
    Stack(Modifier.fillMaxWidth().heightIn(max = u(360)).fadingBar(scroll).verticalScroll(scroll), s(1)) {
        if (rows.isEmpty()) Quiet(tr("タスクを入れられる{what}がありません", "what" to what), size = Size.SM)
        rows.forEachIndexed { ix, row ->
            val on = ix !in form.off
            Line(
                Modifier.fillMaxWidth().heightIn(min = u(32)).semantics { toggleableState = ToggleableState(on) }
                    .tap(tag = "caldav-new:$ix") { form.off = if (on) form.off + ix else form.off - ix },
            ) {
                Tick(on)
                Txt(row.text("name"), Modifier.weight(1f, false), lines = 1)
                if (row.optBoolean("read")) Lock()
            }
        }
    }
    Foot {
        Btn(tr("キャンセル"), fill = Fill.Ghost, tag = "caldav-cancel") { m.layers.close(layer) }
        Btn(tr("追加"), fill = Fill.Primary, tag = "caldav-finish") {
            form.work(m) {
                m.accounts.add(found, rows.filterIndexed { ix, _ -> ix !in form.off }.map { it.text("href") }, form.name.trim(), form.secret.trim())
                m.layers.close(layer)
            }
        }
    }
}

@Composable
private fun AccountForm(m: Mobile, layer: Layer, form: Adding, service: Service) {
    val context = LocalContext.current
    val lan = rememberLan()
    val pick = rememberLauncherForActivityResult(OpenDocument()) { if (it != null) form.file = it }
    fun way(on: Boolean) = if (on) tr("同期する") else if (service.slack) tr("取り込む") else tr("ファイルから取り込む")
    fun missing(): String {
        if (!form.syncs && !service.slack) return if (form.file == null) tr("ファイルを選んでください") else ""
        if (service.slack && (form.syncs || form.listed) && form.host.isBlank()) return tr("Slack リストの URL を入れてください")
        val gaps = listOfNotNull(
            tr("サーバー").takeIf { service.server && form.host.isBlank() }, tr("ユーザー名").takeIf { service.login && form.user.isBlank() }, service.secret.takeIf { form.secret.isBlank() && !(service.slack && m.mirrored) },
        )
        return if (gaps.isEmpty()) "" else tr("{names}を入れてください", "names" to gaps.joinToString(tr("・", "list")))
    }
    fun submit(asked: Boolean = false) {
        val gap = missing()
        if (gap.isNotEmpty()) {
            form.fault = gap
            return
        }
        val target = if (service.slack) form.host.trim() else whole(form.host)
        form.work(m) {
            if (!asked && context.needsLan(listOf(target))) return@work lan { submit(asked = true) }
            if (form.syncs) form.found = m.accounts.discover(service.id, target, form.user, form.secret.trim())
            else {
                val reply = if (service.slack) m.accounts.send(
                    "import", "provider" to if (form.listed) "slack_list" else "slack_reminder", "endpoint" to if (form.listed) target else "", "workspace" to form.place, "token" to form.secret.trim(),
                ) else m.staged(checkNotNull(form.file)) { m.accounts.send("import", "provider" to service.id, "endpoint" to target, "workspace" to form.place, "path" to it.absolutePath) }
                m.layers.close(layer)
                m.load()
            }
        }
    }
    @Composable fun Pick(value: String, tag: String, tip: String, items: List<Choice>) =
        Plain(value, "chevron-down", tag = tag, tip = tip, enabled = !form.busy, wide = true) { at -> m.layers.menu(at, items) }
    @Composable fun Server(hint: String) = Labelled(tr("サーバー")) { Entry(form.host, { form.host = it }, Modifier.fillMaxWidth(), hint, tr("サーバー"), "caldav-url", kind = KeyboardType.Uri) }
    @Composable fun Listed(tag: String) = Labelled(tr("リスト")) { Entry(form.host, { form.host = it }, Modifier.fillMaxWidth(), "https://example.slack.com/lists/…", tr("リスト"), tag, kind = KeyboardType.Uri) }
    @Composable fun Secret() = if (service.slack && m.mirrored) Unit else Labelled(service.secret) { Entry(form.secret, { form.secret = it }, Modifier.fillMaxWidth(), service.secretHint, service.secret, "caldav-password", secret = true) }
    Stack(Modifier.fillMaxWidth()) {
        if (!service.login) Labelled(tr("方法")) {
            Pick(way(form.syncs), "intake-mode", tr("方法"), listOf(true, false).map { on ->
                Choice(way(on), checked = on == form.syncs) {
                    form.syncs = on
                    form.fault = ""
                }
            })
        }
        if (form.syncs) {
            if (service.slack) Listed("caldav-list")
            if (service.server) Server(service.host)
            if (service.login) Labelled(tr("ユーザー名")) { Entry(form.user, { form.user = it }, Modifier.fillMaxWidth(), service.userHint, tr("ユーザー名"), "caldav-user") }
            Secret()
            Labelled(tr("説明")) { Entry(form.name, { form.name = it }, Modifier.fillMaxWidth(), tr("省略可"), tr("説明"), "caldav-name") }
        } else {
            if (service.slack) {
                Labelled(tr("種類")) {
                    Pick(if (form.listed) tr("Slack リスト") else tr("リマインダー"), "intake-slack-kind", tr("種類"), listOf(false to tr("リマインダー"), true to tr("Slack リスト")).map { (on, name) ->
                        Choice(name, checked = on == form.listed) {
                            form.listed = on
                            form.fault = ""
                        }
                    })
                }
                if (form.listed) Listed("intake-list")
                Secret()
            } else {
                val chosen = remember(form.file) {
                    form.file?.let { uri ->
                        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null } ?: uri.lastPathSegment
                    }
                }
                Labelled(tr("ファイル")) { Plain(chosen ?: tr("ファイルを選ぶ"), "folder", tag = "intake-file", enabled = !form.busy, wide = true) { pick.launch(arrayOf("*/*")) } }
                if (service.project) Server(tr("{host}（省略可）", "host" to service.host))
            }
            Labelled(tr("取り込む先")) {
                val spaces = view(m, native("caldav", "command" to "list"))?.rows("workspaces").orEmpty()
                val fresh = Choice(tr("新しいワークスペース"), checked = form.place.isEmpty()) { form.place = "" }
                val rest = spaces.map { row -> Choice(row.text("name"), checked = row.text("id") == form.place) { form.place = row.text("id") } }
                Pick(
                    spaces.firstOrNull { it.text("id") == form.place }?.text("name") ?: fresh.label, "intake-place", tr("取り込む先"),
                    if (rest.isEmpty()) listOf(fresh) else listOf(fresh, Choice(kind = "line")) + rest,
                )
            }
        }
    }
    Foot {
        Btn(tr("キャンセル"), fill = Fill.Ghost, tag = "caldav-cancel", enabled = !form.busy) { m.layers.close(layer) }
        Btn(if (form.syncs) tr("次へ") else tr("取り込む"), fill = Fill.Primary, tag = if (form.syncs) "caldav-connect" else "intake-import", busy = form.busy) { submit() }
    }
}
