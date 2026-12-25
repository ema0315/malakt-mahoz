package app.malakt.mobile

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

private const val FIRST = "claude"

class Served(val row: JSONObject, val own: Connection, val ready: Boolean, val model: String, val effort: String) {
    val id get() = row.text("id")
    val kind get() = row.text("kind")
    val config get() = own.takeIf { ready }
    val name get() = own.called ?: row.text("name")
}

class Listed {
    var rows by mutableStateOf(emptyList<JSONObject>())
    var efforts by mutableStateOf(emptyMap<String, List<String>>())
    var knobs by mutableStateOf(emptyMap<String, List<JSONObject>>())
    val asked = mutableSetOf<String>()
    var next: Connection? = null
    var busy by mutableStateOf(false)
    var fault by mutableStateOf("")
    var current by mutableStateOf("")
}

data class Mindset(val said: JSONObject = JSONObject(), val fault: String = "", val busy: Boolean = false, val turn: Int = 0) {
    val known get() = said.length() > 0
}

private const val ON_PC = "pc:"

@Composable
fun KnowMind(m: Mobile, key: String) = LaunchedEffect(key, m.stamp) { m.askMind(key) }

fun Mobile.mindKey(bot: String = "", chat: String = "") = "$bot/$chat"

fun Mobile.askMind(key: String, vararg entries: Pair<String, Any?>) {
    if (!mirrored) return
    val asked = entries.toMap()
    val ask = native("mind", *entries).with("bot" to key.substringBefore('/'), "chat" to key.substringAfter('/'))
    val lists = "models" in asked
    val chooses = !lists && asked.isNotEmpty()
    val now = minds[key] ?: Mindset()
    if (lists && now.busy) return
    val turn = if (chooses) now.turn + 1 else now.turn
    minds[key] = now.copy(busy = lists, turn = turn)
    val target = profile
    scope.launch {
        val said = try { if (lists) hear(ask) else send(ask, target) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            val mind = minds[key]?.takeIf { target == profile && it.turn == turn } ?: return@launch
            minds[key] = mind.copy(busy = !lists && mind.busy, fault = if (chooses || failure is Away) mind.fault else failure.message.orEmpty())
            if (chooses) fail(failure, "")
            return@launch
        }
        val mind = minds[key]?.takeIf { target == profile && it.turn == turn } ?: return@launch
        minds[key] = mind.copy(said = said, fault = if (asked.isEmpty() && mind.known) mind.fault else said.text("fault"), busy = !lists && mind.busy)
        if (chooses && "service" in asked) askMind(key, "models" to true)
    }
}

private fun Mobile.mind(config: Connection): Mindset? =
    if (config.endpoint.startsWith(ON_PC)) minds[config.endpoint.removePrefix(ON_PC)] ?: Mindset() else null

private fun Mobile.servedByPc(key: String): Served {
    val mind = minds[key] ?: Mindset()
    val row = if (mind.known) mind.said.obj("service") else json("id" to "", "kind" to "pc", "name" to if (mind.fault.isEmpty()) "読み込み中" else "読めません")
    val model = mind.said.text("model")
    return Served(row, Connection(ON_PC + key, model, provider = row.text("id")), mind.known, model, mind.said.text("effort"))
}

fun Mobile.seated(row: JSONObject, served: Served): JSONObject? {
    if (!row.optBoolean("seated")) return row
    val rows = mind(served.own)?.said?.optJSONObject("rows") ?: return row.takeUnless { it.optBoolean("away") }
    return rows.optJSONObject(row.text("id"))
}

fun Mobile.told(config: Connection): List<Pair<String, String>>? = mind(config)?.said?.rows("efforts")?.map { it.text("id") to it.text("name") }

fun Mobile.services() = if (mirrored) minds.values.firstOrNull { it.known }?.said?.rows("services").orEmpty() else base.rows("services")

fun Mobile.connection(row: JSONObject): Connection {
    val id = row.text("id")
    return modelled(id, unsaved["$id.$profile"] ?: runCatching { connections.option(profile, id, services()) }.getOrNull() ?: Connection.make(row))
}

private fun Mobile.modelled(id: String, config: Connection): Connection {
    val model = if (mirrored) "" else base.obj("seats").obj("models").text(id)
    return if (model.isEmpty()) config else config.copy(model = model)
}

val Mobile.standard: String
    get() {
        val seats = base.obj("seats")
        if (seats.optBoolean("settled")) return seats.text("standard")
        return runCatching { connections.read(profile) }.getOrNull()?.selection(services()).orEmpty()
    }

fun Mobile.standing(): Connection? {
    val id = standard.ifEmpty { return null }
    return connections.option(profile, id, services())?.let { modelled(id, it) }
}

fun Mobile.stand(next: Connection?) {
    connections.choose(profile, services(), next)
    val id = next?.selection(services()).orEmpty()
    remember(id, if (next == null) JSONObject() else json(id to next.model))
}

private fun Mobile.remember(service: String?, models: JSONObject) {
    if (mirrored) return
    val seats = base.obj("seats")
    val kept = seats.obj("models")
    val stands = service == null || seats.optBoolean("settled") && service == seats.text("standard")
    if (stands && models.keys().asSequence().all { kept.text(it) == models.text(it) }) return
    val next = seats.with("models" to kept.merged(models))
    changeSeats(seatAsk("standing" to json("service" to service, "models" to models)), if (service == null) next else next.with("standard" to service, "settled" to true))
}

fun Mobile.called(row: JSONObject): String = (if (row.text("kind") == "custom") connection(row).called else null) ?: row.text("name")

fun Mobile.levels(row: JSONObject, own: Connection, model: String): List<Pair<String, String>>? {
    if (!row.optBoolean("effort")) return emptyList()
    val told = listed(own)?.efforts?.get(model) ?: return if (own.agent) null else if (row.text("kind") == "local") emptyList() else efforts
    return if (told.isEmpty()) emptyList() else listOf(efforts.first()) + told.map { it to it }
}

fun Mobile.depths(served: Served) = told(served.own) ?: levels(served.row, served.own, served.model) ?: efforts

fun Mobile.knobs(served: Served): List<JSONObject> = mind(served.own)?.said?.rows("controls") ?: listed(served.own)?.knobs?.get(served.model).orEmpty()

private fun nameOf(knob: JSONObject, value: String) = knob.rows("choices").firstOrNull { it.text("id") == value }

fun Mobile.tuned(served: Served): String? {
    val (depths, knobs) = depths(served) to knobs(served)
    if (depths.isEmpty() && knobs.isEmpty()) return null
    val depth = if (depths.isEmpty()) "" else depths.firstOrNull { it.first == served.effort }?.second ?: "標準"
    val turned = knobs.map { knob ->
        val chosen = nameOf(knob, knob.text("value"))
        val told = if (knob.optBoolean("switch")) chosen?.optBoolean("on") == true else knob.isNull("usual") || knob.text("usual") != knob.text("value")
        if (told) chosen?.text("name").orEmpty() else ""
    }
    return (listOf(depth) + turned).filter { it.isNotEmpty() }.joinToString(" · ").ifEmpty { "標準" }
}

fun Mobile.tunedTip(served: Served) = if (knobs(served).isEmpty()) "考える深さ" else "モデルの設定"

fun Mobile.tuning(served: Served, seat: Seat): List<Choice> {
    val (depths, knobs) = depths(served) to knobs(served)
    val (switches, menus) = knobs.partition { it.optBoolean("switch") }
    return buildList {
        if (depths.isNotEmpty() && knobs.isNotEmpty()) add(Choice("考える深さ", kind = "heading"))
        for ((id, label) in depths) add(Choice(label, checked = id == served.effort) { seat.effort(id) })
        for (knob in menus) {
            if (isNotEmpty()) add(Choice(kind = "line"))
            add(Choice(knob.text("name"), kind = "heading"))
            for (choice in knob.rows("choices")) {
                val id = choice.text("id")
                add(Choice(choice.text("name"), checked = id == knob.text("value")) { seat.param(knob.text("id"), id) })
            }
        }
        if (switches.isNotEmpty() && isNotEmpty()) add(Choice(kind = "line"))
        for (knob in switches) {
            val now = knob.text("value")
            val other = knob.rows("choices").firstOrNull { it.text("id") != now } ?: continue
            add(Choice(knob.text("name"), checked = nameOf(knob, now)?.optBoolean("on") == true) { seat.param(knob.text("id"), other.text("id")) })
        }
    }
}

fun Mobile.tune(served: Served, id: String, value: String) {
    val list = listed(served.own) ?: return
    run {
        send(native("model_param", "provider" to served.id, "model" to served.model, "id" to id, "value" to value))
        val rows = list.knobs[served.model] ?: return@run
        list.knobs = list.knobs + (served.model to rows.map { if (it.text("id") == id) it.with("value" to value) else it })
    }
}

fun Mobile.ready(row: JSONObject, config: Connection): Boolean = runCatching {
    config.validate()
    when (row.text("kind")) {
        "plan" -> connections.plan(profile) != null
        "api" -> config.token.isNotEmpty()
        else -> true
    }
}.getOrDefault(false)

private fun Mobile.listKey(config: Connection) = "$profile.${config.selection(services())}.${if (config.agent) base.text("agentAt") else config.endpoint}"

fun Mobile.listed(config: Connection): Listed? {
    val mind = mind(config) ?: return lists[listKey(config)]
    return Listed().apply {
        rows = mind.said.rows("models")
        busy = mind.busy
        fault = mind.fault
    }
}

fun Mobile.models(config: Connection): List<JSONObject> {
    val row = services().firstOrNull { it.text("id") == config.selection(services()) }
    return listed(config)?.rows.orEmpty().ifEmpty { row?.rows("models").orEmpty() }
}

fun Mobile.modelName(config: Connection, model: String): String {
    val mind = mind(config)
    if (mind != null && !mind.known) return if (mind.fault.isEmpty()) "読み込み中" else "読めません"
    if (mind != null && mind.said.text("model") == model) return mind.said.text("modelName")
    return when (model) {
        "" -> "未選択"
        "default" -> listed(config)?.current?.takeIf { it.isNotEmpty() && it != "default" }?.let { modelName(config, it) } ?: "標準のモデル"
        else -> models(config).firstOrNull { it.text("id") == model }?.text("name") ?: model
    }
}

private fun Mobile.lists(row: JSONObject, config: Connection) = when (row.text("kind")) {
    "plan" -> runCatching { connections.plan(profile) }.getOrNull() != null
    "api" -> config.token.isNotEmpty()
    "local" -> config.endpoint.startsWith("https://") || config.endpoint.startsWith("http://")
    "custom" -> config.endpoint.startsWith("https://")
    else -> ready(row, config)
}

fun Mobile.lists(config: Connection): Boolean {
    if (mind(config) != null) return true
    val id = config.selection(services())
    return services().firstOrNull { it.text("id") == id }?.let { lists(it, config) } == true
}

fun Mobile.listModels(config: Connection, again: Boolean = false) {
    if (mind(config) != null) return askMind(config.endpoint.removePrefix(ON_PC), "models" to true, "again" to again)
    val id = config.selection(services())
    val row = services().firstOrNull { it.text("id") == id } ?: return
    val key = listKey(config)
    val list = lists.getOrPut(key) { Listed() }
    val agent = row.text("kind") == "agent"
    val known = if (agent) config.model in list.asked else list.rows.isNotEmpty() || list.fault.isNotEmpty()
    if (!lists(row, config) || (known && !again)) return
    if (list.busy) {
        if (agent) list.next = config
        return
    }
    list.asked.add(config.model)
    val target = profile
    list.busy = true
    list.fault = ""
    scope.launch {
        try {
            val values = config.json().with("provider" to id)
            if (agent) {
                val reply = send(native("acp", "values" to values.with("pcSecret" to pcSecret(), "fresh" to "$again")), target)
                val models = reply.rows("models")
                val first = json("id" to "default", "name" to "標準のモデル", "group" to "おすすめ")
                list.efforts = models.filter { it.has("efforts") }.associate { it.text("id") to it.strings("efforts") } + ("default" to reply.strings("efforts"))
                list.knobs = models.filter { it.has("controls") }.associate { it.text("id") to it.rows("controls") } + ("default" to reply.rows("controls"))
                list.current = reply.text("current")
                list.rows = listOf(first) + models.filter { it.text("id") != "default" }.map { json("id" to it.text("id"), "name" to it.text("name"), "group" to "利用可能なモデル") }
            } else {
                list.rows = send(native("models", "values" to values), target).rows("models")
                list.efforts = list.rows.filter { it.has("efforts") }.associate { it.text("id") to it.strings("efforts") }
            }
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) {
            list.fault = failure.message.orEmpty()
            list.asked.remove(config.model)
        } finally { list.busy = false }
        list.next?.let {
            list.next = null
            listModels(it)
        }
        val first = list.rows.firstOrNull() ?: return@launch
        if (config.model.isEmpty() && target == profile && connection(row).model.isEmpty()) keep(row, connection(row).copy(model = first.text("id")))
    }
}

fun Mobile.keep(row: JSONObject, next: Connection) = attempt {
    val id = row.text("id")
    val key = "$id.$profile"
    if (!ready(row, next)) {
        unsaved[key] = next
        if (next.model.isNotEmpty()) remember(null, json(id to next.model))
        listModels(next)
    } else {
        if (standard.isEmpty() || wanted == id || standard == id) {
            stand(next)
            wanted = ""
        } else {
            connections.write("option.$id.$profile", next)
            remember(null, json(id to next.model))
        }
        unsaved.remove(key)
        listModels(next)
    }
}

fun Mobile.forget(row: JSONObject) = attempt {
    val id = row.text("id")
    val stood = standard == id
    connections.write("option.$id.$profile", null)
    if (runCatching { connections.read(profile) }.getOrNull()?.selection(services()) == id) connections.write(profile, null)
    remember(if (stood) "" else null, json(id to ""))
    unsaved.remove("$id.$profile")
}

fun Mobile.dropKey(served: Served) {
    val bare = served.own.copy(token = "")
    if (served.kind != "api") return keep(served.row, bare)
    attempt {
        if (runCatching { connections.read(profile) }.getOrNull()?.selection(services()) == served.id) connections.write(profile, bare)
        connections.write("option.${served.id}.$profile", bare)
        unsaved.remove("${served.id}.$profile")
    }
}

fun Mobile.depth(service: String, model: String): String {
    val seats = base.obj("seats")
    return seats.obj("efforts").text("$service:$model").ifEmpty { seats.text("earlier") }
}

fun Mobile.ready(service: String) = services().firstOrNull { it.text("id") == service }?.let { ready(it, connection(it)) } ?: false

fun Mobile.botPick(bot: String) = base.obj("seats").obj("bots").obj(bot)

fun Mobile.seatAsk(vararg entries: Pair<String, Any?>): JSONObject {
    val standard = Seat(this).served()
    val known = services().map { json("service" to it.text("id"), "model" to connection(it).model) }
    return native("seat", "standard" to if (standard.ready) standard.id else "", "service" to standard.id, "known" to known, *entries)
}

fun Mobile.choosePick(bot: String, chat: String, pick: JSONObject) {
    val ask = seatAsk("chosen" to pick.with("bot" to bot, "chat" to chat))
    val seats = base.obj("seats")
    changeSeats(ask, seats.with("bots" to seats.obj("bots").with(bot to pick)))
}

private fun Mobile.changeSeats(ask: JSONObject, next: JSONObject) {
    keepSeats(next)
    val target = profile
    val before = picking
    picking = run {
        before?.join()
        try {
            val kept = send(ask, target)
            if (target == profile) keepSeats(kept)
        } catch (failure: Exception) {
            if (target == profile && failure !is CancellationException) load()
            throw failure
        }
    }
}

suspend fun Mobile.seatsMoved(target: String): JSONObject? {
    if (mirrored) return null
    val head = "talk.$target."
    val picks = JSONObject()
    for ((name, saved) in prefs.all) {
        if (!name.startsWith(head)) continue
        val kept = runCatching { JSONObject(saved as String) }.getOrNull() ?: continue
        val pick = JSONObject()
        for (key in listOf("service", "model", "effort")) if (!kept.isNull(key)) pick.put(key, kept.text(key))
        picks.put(name.removePrefix(head), pick)
    }
    val stood = unsettled()
    if (picks.length() == 0 && stood == null && !(base.obj("seats").optBoolean("moves") && Seat(this).served().ready)) return null
    return try {
        val seats = send(seatAsk("picks" to picks, "standing" to stood), target)
        val editor = prefs.edit()
        for (name in picks.keys()) editor.remove(head + name)
        editor.apply()
        seats
    } catch (cancelled: CancellationException) { throw cancelled }
    catch (_: Exception) { null }
}

private fun Mobile.unsettled(): JSONObject? {
    if (base.obj("seats").optBoolean("settled") || runCatching { connections.read(profile) }.isFailure) return null
    val models = JSONObject()
    for (row in services()) {
        val id = row.text("id")
        runCatching { connections.option(profile, id, services()) }.getOrNull()?.let { models.put(id, it.model) }
    }
    return json("service" to standard, "models" to models, "moved" to true)
}

fun Mobile.usable(config: Connection) = services().firstOrNull { it.text("id") == config.selection(services()) }?.let { ready(it, config) } ?: true

fun Mobile.ownChoices() = JSONObject().also { own ->
    for (bot in shell.rows("bots")) {
        val talk = Talk(this, bot.text("id"))
        val served = talk.served()
        val config = served.config
        if (config != null) own.put(talk.bot, JSONObject(talk.fields(served, config)))
    }
}

class Seat(private val m: Mobile, private val talk: Talk? = null, private val mind: String? = null) {
    private val place get() = mind ?: talk?.let { m.mindKey(it.bot, it.id) } ?: m.mindKey()

    fun served(): Served {
        if (m.mirrored) return m.servedByPc(place)
        val services = m.services()
        val chosen = talk?.asked?.text("service").orEmpty()
        val standard = m.wanted.ifEmpty { m.standard }.ifEmpty { FIRST }
        val row = services.firstOrNull { it.text("id") == chosen.ifEmpty { standard } } ?: services.firstOrNull() ?: JSONObject()
        val own = m.connection(row)
        val model = talk?.asked?.text("model").orEmpty().ifEmpty { own.model }
        val effort = talk?.asked?.text("effort").orEmpty().ifEmpty { m.depth(row.text("id"), model) }.ifEmpty { "default" }
        val offered = m.levels(row, own, model)?.any { it.first == effort } ?: true
        return Served(row, own, m.ready(row, own), model, if (offered) effort else "default")
    }

    fun service(id: String) {
        if (m.mirrored) return m.askMind(place, "service" to id)
        val row = m.services().firstOrNull { it.text("id") == id } ?: return
        if (talk != null) talk.choose("service" to id, "model" to null, "effort" to null)
        else {
            m.wanted = id
            m.keep(row, m.connection(row))
        }
        m.listModels(m.connection(row))
    }

    fun model(id: String) {
        if (m.mirrored) return m.askMind(place, "model" to id)
        val served = served()
        if (talk != null) talk.choose("model" to id, "effort" to null)
        if (talk == null || served.own.model.isEmpty()) m.keep(served.row, served.own.copy(model = id))
        else if (served.own.agent) m.listModels(served.own.copy(model = id))
    }

    fun effort(id: String) {
        if (m.mirrored) return m.askMind(place, "effort" to id)
        if (talk != null) talk.choose("effort" to id)
        else {
            val served = served()
            m.run {
                m.send(m.seatAsk("picked" to json("service" to served.id, "model" to served.model, "effort" to id)))
                m.load()
            }
        }
    }

    fun param(id: String, value: String) {
        if (m.mirrored) return m.askMind(place, "param" to json("id" to id, "value" to value))
        m.tune(served(), id, value)
    }
}
