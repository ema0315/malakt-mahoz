package app.malakt.mobile

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import androidx.compose.ui.semantics.AccessibilityAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.*
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

private val LEAVING = setOf("lock-now", "今日")
private val OTHERS = setOf("設定", "メニュー")
private val SOMETIMES = setOf("lock_now", "language", "caught", "custom", "server", "plan", "key", "agent", "effort", "coordinator", "reminders", "catch_os", "AutoLock", "LockedNotices", "AiBrowserLinks", "AiSlackBrowser")

private const val DEEP = 3
private val PARTS = mapOf(
    "home" to 8, "menu" to 15, "list" to 30, "task" to 61, "chat" to 15, "timer" to 13, "pomodoro" to 16, "browser" to 7, "terminal" to 8, "artifact" to 11,
    "AppIcon" to 85, "Keys" to 152, "Accent" to 23, "Light" to 23, "Dark" to 23, "AiService" to 14, "Themes" to 13, "Plugins" to 15, "TimeBasis" to 5,
    "AiRules" to 8, "Devices" to 9, "CalDav" to 9, "AiModel" to 4, "AiCoordinator" to 5, "AiEffort" to 5, "Scene" to 4, "Layouts" to 4, "StatsPeriod" to 4,
    "DoneRoles" to 4, "Feel" to 3, "People" to 3, "TaskDue" to 3, "AiRoutines" to 2, "AiSchedules" to 2, "Density" to 2, "TextZoom" to 2, "ButtonSize" to 2, "StatsWeek" to 2, "McpHttp" to 2, "McpKeyless" to 2, "Font" to 4, "MonoFont" to 4, "BrowserData" to 2,
)
private val BAR = mapOf("app-menu > 配色" to 2, "app-menu > タブを追加" to 5, "app-menu > プロファイル" to 3)
private val FACES = mapOf("表示テーマ" to 8, "表示テーマ > menu:背景" to 5, "表示テーマ > menu:配色" to 3, "表示テーマ > menu:フォント" to 2)
private val TABLE = mapOf(
    "統計" to 2, "統計 > stats-basis" to 3, "filter:status" to 2, "filter:role" to 2, "filter:priority" to 2, "filter:sort" to 5, "filter:sort > menu:列" to 3, "quick-due" to 5,
)
private val INSIDE = mapOf(
    "timer" to FACES + ("表示テーマ > menu:終了音" to 8),
    "pomodoro" to FACES + mapOf("表示テーマ > menu:作業終了音" to 8, "表示テーマ > menu:休憩終了音" to 8),
    "list" to TABLE,
    "task" to mapOf("p-repeat" to 3, "p-estimate" to 4),
    "chat" to mapOf("model" to 3, "model > sheet-service" to 9, "chat-menu" to 2, "bot-face" to 17, "bot-face > bot-icon" to 42, "bot-face > bot-service" to 9),
    "artifact" to mapOf("edit-artifact" to 3),
)
private val PLACES = listOf("home", "menu", "list", "task", "chat", "timer", "pomodoro", "browser", "terminal", "artifact")

data class Slice(val name: String, val section: String, val part: Int, val parts: Int, val under: String = "") {
    override fun toString() = listOf(name, under).filter { it.isNotEmpty() }.joinToString(" > ") + if (parts == 1) "" else " ${part + 1} of $parts"
}

private fun inside(name: String) = if (name in PLACES) BAR + INSIDE[name].orEmpty() else emptyMap()

private fun split(name: String, section: String) =
    (mapOf("" to (PARTS[name] ?: 1)) + inside(name)).flatMap { (under, parts) -> List(parts) { Slice(name, section, it, parts, under) } }

private fun rowsOf(settings: JSONObject) = settings.rows("pages").flatMap { it.rows("sections") }.flatMap { section -> section.rows("rows").map { section.text("id") to it } }

fun slices(settings: JSONObject) = PLACES.flatMap { split(it, "") } + rowsOf(settings).flatMap { (section, row) -> split(row.text("id"), section) }

@RunWith(Parameterized::class)
open class ControlTest(private val slice: Slice) : Screens() {
    companion object {
        @JvmStatic @Parameterized.Parameters(name = "{0}") fun all(): List<Slice> {
            val empty = File(InstrumentationRegistry.getInstrumentation().targetContext.filesDir, "${UUID.randomUUID()}.sqlite3")
            return slices(JSONObject(Main.call(empty.path, screen("settings", "q" to "").toString())))
        }
    }

    @Test fun answers() = if (slice.section.isEmpty()) placeAnswers() else withCalendar { rowAnswers() }

    private fun place(kind: String, id: String = "") = on {
        window.menu = false
        window.task = ""
        window.go(Place(kind, id))
    }

    private fun placeAnswers() = when (slice.name) {
        "home" -> {
            write(CAT)
            answers("", LEAVING) { place("home") }
        }
        "menu" -> {
            write(CAT)
            answers("", LEAVING) {
                on {
                    window.task = ""
                    window.go(Place())
                    window.menu = true
                }
            }
        }
        "list" -> answers("", LEAVING) {
            place("list", "all")
            if (m.shell.rows("workspaces").isEmpty() || ask(screen("list", "scope" to "all", "tab" to "open", "q" to "")).rows("rows").isEmpty()) write(CAT)
        }
        "task" -> answers("", LEAVING) {
            val id = write(CAT)
            change("comment", "id" to id, "body" to NAMELESS)
            on {
                window.menu = false
                window.go(Place("list", "all"))
                window.task = id
            }
        }
        "chat" -> answers("", LEAVING + "新しいチャット") { place("bot", m.base.text("mainBotId")) }
        "artifact" -> answers("", LEAVING) {
            place("artifact", ask(edit("new_artifact", "task" to null, "kind" to "markdown", "body" to CAT)).text("id"))
            await("edit-artifact")
        }
        else -> answers("", LEAVING) { place(slice.name) }
    }

    private fun rowAnswers() {
        val rows = rowsOf(ask(screen("settings", "q" to ""))).filter { it.first == slice.section }.map { it.second }
        val row = rows.single { it.text("id") == slice.name }
        val tag = "setting:${slice.name}"
        val sometimes = slice.name in SOMETIMES || row.text("look") in SOMETIMES
        if (slice.section == "AiModel") on { connections.write("option.local.$mine", Connection("https://r5mt28.example/changing", "xn3v7k", provider = "local")) }
        if (slice.name == "LockBot") on {
            authentication = mine to true
            verified(true)
        }
        val open = {
            on { settings(slice.section) }
            until { rows.any { shown("setting:${it.text("id")}") } }
        }
        open()
        if (!shown(tag)) {
            when (slice.section) {
                "App" -> change("put", "kind" to "settings", "id" to "", "key" to "AppNameShown", "value" to true)
                "DoneNotices" -> change("put", "kind" to "settings", "id" to "", "key" to "DoneOn", "value" to true)
            }
            runCatching { ui.waitUntil(if (sometimes) 1_000 else 5_000) { ui.waitForIdle(); shown(tag) } }
        }
        if (row.text("look") == "version") assertTrue("the version is missing", shown("app-version"))
        else if (shown(tag)) answers(tag, LEAVING, true, open)
        else assertTrue("${slice.name} is missing", sometimes)
    }

    private var left = 0

    private val gate = object : Instrumentation.ActivityMonitor() {
        override fun onStartActivity(intent: Intent): Instrumentation.ActivityResult? {
            if (intent.component?.packageName == app.packageName) return null
            left += 1
            return Instrumentation.ActivityResult(Activity.RESULT_CANCELED, null)
        }
    }

    private fun gated(block: () -> Unit) {
        runner.addMonitor(gate)
        try { block() } finally { runner.removeMonitor(gate) }
    }

    protected open fun departures() = left

    private fun roots() = ui.onAllNodes(isRoot(), true).fetchSemanticsNodes()

    private fun everyNode(node: SemanticsNode): List<SemanticsNode> = listOf(node) + node.children.flatMap(::everyNode)

    private fun sight() = roots().flatMap(::everyNode).map { node ->
        node.config.filterNot { it.value is AccessibilityAction<*> || it.value is Function<*> }.joinToString { "${it.key.name}=${it.value}" } + node.boundsInRoot.size
    } + listOf(m.window.place.toString(), m.window.task, m.window.menu.toString(), m.layers.notice?.toString().orEmpty(), m.layers.stack.size.toString(), (departures() + asked).toString())

    private fun handle(node: SemanticsNode): String {
        val config = node.config
        val name = config.getOrNull(SemanticsProperties.TestTag) ?: config.getOrNull(SemanticsProperties.ContentDescription)?.joinToString()
            ?: everyNode(node).firstNotNullOfOrNull { it.config.getOrNull(SemanticsProperties.Text) }?.joinToString { it.text }
        return name.orEmpty()
    }

    private fun handles(within: String): List<String> {
        val whole = roots().last()
        val from = if (within.isEmpty()) whole else everyNode(whole).firstOrNull { it.config.getOrNull(SemanticsProperties.TestTag) == within } ?: return emptyList()
        val open = everyNode(from).filter { SemanticsActions.OnClick in it.config && SemanticsProperties.Disabled !in it.config && SemanticsActions.SetText !in it.config }
        return open.filter { it.config.getOrNull(SemanticsProperties.Selected) != true }.ifEmpty { open }.map(::handle).filter { it.isNotEmpty() }.distinct()
    }

    private fun press(handle: String): Boolean {
        val found = ui.onAllNodes(SemanticsMatcher("answers as $handle") { SemanticsActions.OnClick in it.config && handle(it) == handle }, true)
        if (found.fetchSemanticsNodes().isEmpty()) return false
        val node = found.onLast()
        if (runCatching { node.assertIsDisplayed() }.isFailure) runCatching { node.performScrollTo() }
        metered("tap $handle") {
            node.performSemanticsAction(SemanticsActions.OnClick)
            ready()
        }
        return true
    }

    private data class Spot(val layers: List<Layer>, val place: Place, val task: String, val menu: Boolean)

    private fun spot() = Spot(m.layers.stack.toList(), m.window.place, m.window.task, m.window.menu)

    private fun standing(handle: String) = ui.onAllNodes(SemanticsMatcher("stands as $handle") {
        SemanticsActions.OnClick in it.config && SemanticsProperties.Disabled !in it.config && handle(it) == handle
    }, true).fetchSemanticsNodes().isNotEmpty()

    private fun chosen(handle: String) =
        ui.onAllNodes(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true) and SemanticsMatcher("answers as $handle") { handle(it) == handle }, true).fetchSemanticsNodes().isNotEmpty()

    private fun answers(within: String, leaving: Set<String>, opened: Boolean = false, open: () -> Unit) {
        val silent = mutableListOf<String>()
        val known = mutableSetOf<String>()
        val trail = mutableListOf<Spot>()
        val asks = within.startsWith("setting:")
        val aim = slice.under.split(" > ").filter { it.isNotEmpty() }
        val apart = inside(slice.name).keys
        fun stored() = if (asks) ask(screen("settings", "q" to "")).toString() else ""
        fun walk(path: List<String>, from: Int) = path.withIndex().drop(from).all { (at, step) ->
            press(step).also {
                while (trail.size > at + 1) trail.removeAt(trail.lastIndex)
                trail += spot()
            }
        }
        fun enter(path: List<String>): Boolean {
            ui.runOnUiThread { m.layers.clear() }
            ready()
            open()
            ready()
            trail.clear()
            trail += spot()
            return walk(path, 0)
        }
        fun goBack(path: List<String>): Boolean {
            val now = spot()
            val at = trail.indices.lastOrNull { it <= path.size && trail[it].copy(layers = emptyList()) == now.copy(layers = emptyList()) && now.layers.take(trail[it].layers.size) == trail[it].layers } ?: return false
            val over = now.layers.drop(trail[at].layers.size)
            if (over.isNotEmpty()) {
                ui.runOnUiThread { over.asReversed().forEach(m.layers::close) }
                ready()
            }
            return walk(path, at)
        }
        fun answered(one: String): Boolean {
            val before = sight()
            val kept = stored()
            return !press(one) || runCatching { ui.waitUntil(5_000) { ui.waitForIdle(); sight() != before || stored() != kept } }.isSuccess
        }
        fun look(path: List<String>, below: Set<String>, part: Int, parts: Int) {
            if (path.isEmpty()) runCatching { ui.waitUntil(5_000) { ui.waitForIdle(); handles(within).isNotEmpty() } }
            val here = handles(if (path.isEmpty()) within else "").filter { it !in below && sort(it) !in leaving && known.add(sort(it)) }
            val next = aim.getOrNull(path.size)
            if (next != null) assertTrue("$next is missing in $here", next in here)
            for ((at, one) in here.withIndex()) {
                if (if (next != null) one != next else at % parts != part % here.size) continue
                val again = goBack(path) && standing(one)
                if (!again && !enter(path)) continue
                if (here.size > 1 && chosen(one)) continue
                var layers = m.layers.stack.toList()
                val under = handles("").toSet()
                if (!answered(one)) {
                    val fresh = again && enter(path)
                    layers = m.layers.stack.toList()
                    if (!fresh || !answered(one)) {
                        silent += (path + one).joinToString(" > ")
                        continue
                    }
                }
                if (one in OTHERS || path.count { it != "app-menu" } + 1 >= DEEP || m.layers.stack.all { it in layers }) continue
                while (trail.size > path.size + 1) trail.removeAt(trail.lastIndex)
                trail += spot()
                if (next != null) look(path + one, under, part, parts)
                else if ((path + one).joinToString(" > ") in apart) continue
                else if (here.size < parts) look(path + one, under, part / here.size, (parts - at + here.size - 1) / here.size)
                else look(path + one, under, 0, 1)
            }
        }
        gated {
            if (opened) trail += spot() else enter(emptyList())
            look(emptyList(), emptySet(), slice.part, slice.parts)
        }
        val writes = roots().flatMap(::everyNode).any { it.config.getOrNull(SemanticsProperties.TestTag) == within && everyNode(it).any { one -> SemanticsActions.SetText in one.config || SemanticsActions.SetProgress in one.config } }
        assertTrue("$within has nothing to press", known.isNotEmpty() || writes)
        assertEquals("$within ${known.size}", emptyList<String>(), silent)
    }
}
