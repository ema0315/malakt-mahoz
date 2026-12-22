package app.malakt.mobile

import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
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
    val secret get() = if (login) "パスワード" else if (project) "API キー" else "トークン"
    val host get() = mapOf("nextcloud" to "cloud.example.com", "redmine" to "redmine.example.com", "backlog" to "example.backlog.jp")[id] ?: "caldav.example.com"
}

private val services = listOf(
    Service("fastmail", "Fastmail", "mail"), Service("nextcloud", "Nextcloud", "cloud"), Service("caldav", "その他の CalDAV アカウント", "server"),
    Service("notion", "Notion", "book"), Service("redmine", "Redmine", "bug"), Service("backlog", "Backlog", "layers"),
    Service("clickup", "ClickUp", "check-check"), Service("slack", "Slack", "message-square"),
)

private fun whole(text: String) = text.trim().let { if (it.isEmpty() || "://" in it) it else "https://$it" }

private val clock = DateTimeFormatter.ofPattern("yyyy/MM/dd HH:mm")

private class Accounts(val m: Mobile) {
    private val profile = m.profile
    private val prefix = "caldav.$profile."
    var catalog by mutableStateOf<JSONObject?>(null)
        private set
    var busy by mutableStateOf("")
        private set
    val faults = mutableStateMapOf<String, String>()
    var fault by mutableStateOf("")

    private fun stored(account: JSONObject): String {
        val kept = m.connections.read(prefix + account.text("id"))
        check(kept != null && kept.endpoint == account.text("server") && kept.model == account.text("binding") && kept.token.isNotEmpty()) { "パスワードかトークンを入力し直してください" }
        return kept.token
    }

    suspend fun send(command: String, values: JSONObject, token: String = "", keep: String = ""): JSONObject {
        val reply = m.send(native("caldav", "command" to command, "values" to values), profile)
        val id = if (command == "add") reply.text("added") else keep
        if (command == "remove") m.connections.write(prefix + values.text("id"), null)
        val row = reply.rows("accounts").firstOrNull { it.text("id") == id }
        if (token.isNotEmpty() && row != null) m.connections.write(prefix + id, Connection(row.text("server"), row.text("binding"), token))
        if (m.profile == profile && !m.locked) catalog = reply
        return reply
    }

    fun load() = work("") { send("list", json()) }
    fun link(account: JSONObject, calendar: String, workspace: String) = work("") { send("link", json("id" to account.text("id"), "calendar" to calendar, "workspace" to workspace)) }
    fun remove(account: JSONObject) = work("") { send("remove", json("id" to account.text("id"))) }
    fun refresh(account: JSONObject) = work(account.text("id")) { reach("refresh", account, stored(account)) }
    fun sync(account: JSONObject) = work(account.text("id")) {
        reach("sync", account, stored(account))
        m.load()
    }

    suspend fun reach(command: String, account: JSONObject, token: String) {
        val id = account.text("id")
        val values = json("id" to id, "endpoint" to account.text("endpoint"), "model" to account.text("model"), "token" to token)
        val reply = send(command, values, if (command == "refresh") token else "", id)
        faults.remove(id)
        m.say(reply.text("message"))
    }

    private fun work(id: String, block: suspend () -> Unit) {
        if (busy.isNotEmpty() || m.locked) return
        busy = id.ifEmpty { "list" }
        fault = ""
        m.scope.launch {
            try { block() }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) {
                val text = failure.message ?: "同期できませんでした"
                if (id.isEmpty()) fault = text else faults[id] = text
            } finally { busy = "" }
        }
    }
}

@Composable
fun CalDav(m: Mobile) {
    val accounts = remember(m.profile) { Accounts(m) }
    LaunchedEffect(accounts) { accounts.load() }
    Stack(Modifier.fillMaxWidth().testTag("caldav"), s(1)) {
        accounts.catalog?.let { catalog ->
            for (account in catalog.rows("accounts")) key(account.text("id")) {
                AccountRow(m, accounts, account)
                accounts.faults[account.text("id")]?.let { Txt(it, Modifier.padding(start = s(6)), Size.XS, C.danger) }
                for (row in account.rows("calendars")) key(row.text("id")) { CalendarRow(m, accounts, catalog, account, row) }
            }
            Btn("連携を追加", "plus", size = Big.S, tag = "caldav-add") { m.layers.dialog("連携を追加") { layer -> AddAccount(m, layer, accounts) } }
        }
        if (accounts.fault.isNotEmpty()) Fault(accounts.fault) { accounts.fault = "" }
    }
}

@Composable
private fun AccountRow(m: Mobile, accounts: Accounts, account: JSONObject) {
    val id = account.text("id")
    val name = account.text("name")
    val at = account.rows("calendars").filter { !it.isNull("synced") }.maxOfOrNull { it.optLong("synced") }
    Tucked(head = {
        Icon(services.firstOrNull { it.name == account.text("service") }?.icon ?: "server", size = rem(1), tint = C.mutedText)
        Txt(name, Modifier.weight(1f), lines = 2)
    }) {
        if (accounts.busy == id) Quiet("同期中…", lines = 1)
        else if (id in accounts.faults) Icon("cloud-alert", size = rem(1), tint = C.danger)
        else if (at != null) Quiet("${Instant.ofEpochMilli(at).atZone(ZoneId.systemDefault()).format(clock)} に同期", lines = 1)
        Row {
            Btn(icon = "refresh-cw", fill = Fill.Ghost, size = Big.S, tip = "今すぐ同期", tag = "caldav-sync:$id", enabled = accounts.busy.isEmpty()) { accounts.sync(account) }
            Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.S, tip = "$name の操作", tag = "caldav-menu:$id", place = { at ->
                m.layers.menu(at, listOf(
                    Choice("一覧を読み直す", "list-restart") { accounts.refresh(account) },
                    Choice("認証情報を変更", "key-round") { m.layers.dialog(name) { layer -> Reenter(m, layer, accounts, account) } },
                    Choice(kind = "line"),
                    Choice("アカウントを外す", "trash", danger = true) {
                        m.layers.confirm("アカウントを外す", "「$name」との同期をやめます。", "外す") { accounts.remove(account) }
                    },
                ))
            }) {}
        }
    }
}

@Composable
private fun CalendarRow(m: Mobile, accounts: Accounts, catalog: JSONObject, account: JSONObject, row: JSONObject) {
    val id = row.text("id")
    val name = row.text("name")
    val current = row.text("workspace")
    val spaces = catalog.rows("workspaces")
    val taken = catalog.rows("accounts").flatMap { it.rows("calendars") }.map { it.text("workspace") }.toSet() - setOf("", current)
    Tucked(Modifier.padding(start = s(6)), head = {
        Txt(name, Modifier.weight(1f), lines = 2)
        if (row.optBoolean("read")) Icon("lock", Modifier.semantics { contentDescription = "読み取りのみ" }, rem(1), C.mutedText)
    }) {
        Select(
            spaces.firstOrNull { it.text("id") == current }?.text("name") ?: "接続しない", Modifier.widthIn(max = u(160)), "caldav-link:$id", "$name のワークスペース",
            small = true, enabled = accounts.busy.isEmpty(),
        ) { at ->
            m.layers.menu(at, listOf(Choice("接続しない", checked = current.isEmpty()) { accounts.link(account, id, "") }, Choice(kind = "line")) + spaces.filter { it.text("id") !in taken }.map { space ->
                Choice(space.text("name"), checked = space.text("id") == current) { accounts.link(account, id, space.text("id")) }
            })
        }
    }
}

@Composable
private fun Labelled(name: String, content: @Composable () -> Unit) = Line(Modifier.fillMaxWidth(), s(3)) {
    Quiet(name, Modifier.width(u(88)), Size.SM)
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
                accounts.reach("refresh", account, token)
                m.layers.close(layer)
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: "保存できませんでした" }
            finally { busy = false }
        }
    }
    Stack(Modifier.fillMaxWidth(), s(3)) {
        Entry(token, { token = it }, Modifier.fillMaxWidth(), "パスワード・トークン", tag = "caldav-token", secret = true, enabled = !busy, action = ImeAction.Go, done = ::save)
        if (fault.isNotEmpty()) Fault(fault) { fault = "" }
        Foot {
            Btn("キャンセル", fill = Fill.Ghost, tag = "caldav-cancel", enabled = !busy) { m.layers.close(layer) }
            Btn("保存", fill = Fill.Primary, tag = "caldav-save", enabled = token.isNotEmpty(), busy = busy) { save() }
        }
    }
}

@Composable
private fun AddAccount(m: Mobile, layer: Layer, accounts: Accounts) {
    var service by remember { mutableStateOf<Service?>(null) }
    Stack(Modifier.fillMaxWidth(), s(1)) {
        val chosen = service
        if (chosen != null) AccountForm(m, layer, accounts, chosen)
        else for (row in services) {
            Line(Modifier.fillMaxWidth().heightIn(min = u(40)).press("caldav-pick:${row.id}", row.name, corner = Round.md) { service = row }.padding(horizontal = s(3)), s(3)) {
                Icon(row.icon, size = rem(1), tint = C.mutedText)
                Txt(row.name, Modifier.weight(1f))
                Icon("chevron-right", size = rem(1), tint = C.mutedText)
            }
            if (row.id == "caldav") Box(Modifier.fillMaxWidth().height(1.dp).background(C.border))
        }
    }
}

@Composable
private fun AccountForm(m: Mobile, layer: Layer, accounts: Accounts, service: Service) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var syncs by remember { mutableStateOf(service.login) }
    var host by remember { mutableStateOf("") }
    var user by remember { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }
    var place by remember { mutableStateOf("") }
    var listed by remember { mutableStateOf(false) }
    var file by remember { mutableStateOf<Uri?>(null) }
    var fault by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    val pick = rememberLauncherForActivityResult(OpenDocument()) { if (it != null) file = it }
    val ready = if (syncs) secret.isNotEmpty() && (!service.login || user.isNotEmpty()) && (!(service.server || service.slack) || host.isNotBlank())
    else if (service.slack) secret.isNotEmpty() && (!listed || host.isNotBlank()) else file != null
    fun way(on: Boolean) = if (on) "同期する" else if (service.slack) "取り込む" else "ファイルから取り込む"
    fun submit() {
        if (busy || m.locked || !ready) return
        busy = true
        fault = ""
        scope.launch {
            try {
                val target = if (service.slack) host.trim() else whole(host)
                val from = file
                val reply = if (syncs) accounts.send("add", json("name" to name, "provider" to service.id, "endpoint" to target, "model" to user, "token" to secret), secret)
                else if (service.slack) accounts.send("import", json("provider" to if (listed) "slack_list" else "slack_reminder", "endpoint" to if (listed) target else "", "workspace" to place, "token" to secret))
                else m.staged(checkNotNull(from)) { accounts.send("import", json("provider" to service.id, "endpoint" to target, "workspace" to place, "path" to it.absolutePath)) }
                m.layers.close(layer)
                m.say(reply.text("message"))
                m.load()
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (failure: Exception) { fault = failure.message ?: "接続できませんでした" }
            finally { busy = false }
        }
    }
    @Composable fun Pick(value: String, tag: String, tip: String, items: List<Choice>) =
        Select(value, Modifier.fillMaxWidth(), tag, tip, small = true, enabled = !busy) { at -> m.layers.menu(at, items) }
    @Composable fun Server(hint: String) = Labelled("サーバー") { Entry(host, { host = it }, Modifier.fillMaxWidth(), hint, "サーバー", "caldav-url", small = true, kind = KeyboardType.Uri) }
    @Composable fun Listed(tag: String) = Labelled("リスト") { Entry(host, { host = it }, Modifier.fillMaxWidth(), "https://example.slack.com/lists/…", "リスト", tag, small = true, kind = KeyboardType.Uri) }
    @Composable fun Secret() = Labelled(service.secret) { Entry(secret, { secret = it }, Modifier.fillMaxWidth(), tip = service.secret, tag = "caldav-password", small = true, secret = true) }
    Stack(Modifier.fillMaxWidth(), s(3)) {
        Stack(Modifier.fillMaxWidth()) {
            if (!service.login) Labelled("方法") { Pick(way(syncs), "intake-mode", "方法", listOf(false, true).map { on -> Choice(way(on), checked = on == syncs) { syncs = on } }) }
            if (syncs) {
                if (service.slack) Listed("caldav-list")
                if (service.server) Server(service.host)
                if (service.login) Labelled("ユーザー名") { Entry(user, { user = it }, Modifier.fillMaxWidth(), tip = "ユーザー名", tag = "caldav-user", small = true) }
                Secret()
                Labelled("説明") { Entry(name, { name = it }, Modifier.fillMaxWidth(), "省略可", "説明", "caldav-name", small = true) }
            } else {
                if (service.slack) {
                    Labelled("種類") {
                        Pick(if (listed) "リスト" else "リマインダー", "intake-slack-kind", "種類", listOf(
                            Choice("リマインダー", checked = !listed) { listed = false }, Choice("リスト", checked = listed) { listed = true },
                        ))
                    }
                    if (listed) Listed("intake-list")
                    Secret()
                } else {
                    val chosen = remember(file) {
                        file?.let { uri ->
                            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null } ?: uri.lastPathSegment
                        }
                    }
                    Labelled("ファイル") { Btn(chosen ?: "ファイルを選ぶ", "folder", Modifier.fillMaxWidth(), size = Big.S, tag = "intake-file") { pick.launch(arrayOf("*/*")) } }
                    if (service.project) Server("${service.host}（省略可）")
                }
                Labelled("取り込み先") {
                    val spaces = accounts.catalog?.rows("workspaces").orEmpty()
                    Pick(spaces.firstOrNull { it.text("id") == place }?.text("name") ?: "新しいワークスペース", "intake-place", "取り込み先",
                        listOf(Choice("新しいワークスペース", checked = place.isEmpty()) { place = "" }) + spaces.map { row -> Choice(row.text("name"), checked = row.text("id") == place) { place = row.text("id") } })
                }
            }
        }
        if (fault.isNotEmpty()) Fault(fault) { fault = "" }
        Foot {
            Btn("キャンセル", fill = Fill.Ghost, tag = "caldav-cancel", enabled = !busy) { m.layers.close(layer) }
            Btn(if (syncs) "次へ" else "取り込む", fill = Fill.Primary, tag = if (syncs) "caldav-connect" else "intake-import", enabled = ready, busy = busy) { submit() }
        }
    }
}
