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
private val SOMETIMES = setOf("lock_now", "caught", "custom", "server", "plan", "key", "agent", "effort", "coordinator", "reminders", "catch_os", "AutoLock", "LockedNotices", "AiBrowserLinks", "AiSlackBrowser")

private const val DEEP = 3
private val PARTS = mapOf(
    "home" to 8, "menu" to 15, "list" to 30, "task" to 50, "chat" to 15, "timer" to 13, "pomodoro" to 17, "browser" to 7, "terminal" to 8, "artifact" to 11,
    "AppIcon" to 85, "Keys" to 33, "Accent" to 23, "Light" to 23, "Dark" to 23, "AiService" to 14, "Themes" to 7, "Plugins" to 6, "TimeBasis" to 5,
    "AiRules" to 4, "Devices" to 4, "CalDav" to 5, "AiModel" to 3, "AiCoordinator" to 3, "AiEffort" to 3, "Scene" to 3, "Layouts" to 2, "StatsPeriod" to 2,
)
private val PLACES = listOf("home", "menu", "list", "task", "chat", "timer", "pomodoro", "browser", "terminal", "artifact")

data class Slice(val name: String, val section: String, val part: Int, val parts: Int) {
    override fun toString() = if (parts == 1) name else "$name ${part + 1} of $parts"
}

private fun split(name: String, section: String) = (PARTS[name] ?: 1).let { parts -> List(parts) { Slice(name, section, it, parts) } }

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
        if (shown(tag)) answers(tag, LEAVING, open)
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
        node.performSemanticsAction(SemanticsActions.OnClick)
        ready()
        return true
    }

    private fun sort(handle: String) = handle.replace(Regex("[0-9A-HJKMNP-TV-Z]{26}|[0-9a-f-]{36}|\\d+"), "#")

    private fun answers(within: String, leaving: Set<String>, open: () -> Unit) {
        val silent = mutableListOf<String>()
        val known = mutableSetOf<String>()
        var shares = false
        fun stored() = if (within.startsWith("setting:")) ask(screen("settings", "q" to "")).toString() else ""
        fun enter(path: List<String>): Boolean {
            ui.runOnUiThread { m.layers.clear() }
            ready()
            open()
            ready()
            return path.all(::press)
        }
        fun look(path: List<String>, below: Set<String>) {
            if (!enter(path)) return
            if (path.isEmpty()) runCatching { ui.waitUntil(5_000) { ui.waitForIdle(); handles(within).isNotEmpty() } }
            val whole = handles(if (path.isEmpty()) within else "")
            val here = whole.filter { it !in below && sort(it) !in leaving && known.add(sort(it)) }
            val shared = !shares && here.size > 1
            if (shared) shares = true
            for (one in if (shared) here.filterIndexed { at, _ -> at % slice.parts == slice.part } else here) {
                if (!enter(path)) continue
                if (ui.onAllNodes(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true) and SemanticsMatcher("answers as $one") { handle(it) == one }, true).fetchSemanticsNodes().isNotEmpty() && here.size > 1) continue
                val before = sight()
                val kept = stored()
                val layers = m.layers.stack.size
                val under = handles("").toSet()
                if (!press(one)) continue
                if (runCatching { ui.waitUntil(5_000) { ui.waitForIdle(); sight() != before || stored() != kept } }.isFailure) silent += (path + one).joinToString(" > ")
                else if (one !in OTHERS && path.size + 1 < DEEP && m.layers.stack.size > layers) look(path + one, under)
            }
        }
        gated { look(emptyList(), emptySet()) }
        val writes = roots().flatMap(::everyNode).any { it.config.getOrNull(SemanticsProperties.TestTag) == within && everyNode(it).any { one -> SemanticsActions.SetText in one.config || SemanticsActions.SetProgress in one.config } }
        assertTrue("$within has nothing to press", known.isNotEmpty() || writes)
        assertEquals("$within ${known.size}", emptyList<String>(), silent)
    }
}
