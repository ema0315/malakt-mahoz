package app.malakt.mobile

import org.junit.Assert.assertTrue
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.test.hasText
import android.app.Application
import android.app.Instrumentation
import android.content.ComponentName
import android.content.ContentValues
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Bitmap
import android.os.Bundle
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.view.View
import android.view.WindowInsets
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import java.io.File
import java.time.ZoneId
import java.util.Locale
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.AfterClass
import org.junit.Before
import org.junit.Rule
import org.junit.rules.ExternalResource
import org.junit.rules.RuleChain
import org.junit.runner.Description
import org.junit.runners.model.Statement

private val APP_MENU = setOf("配色", "タブを追加", "bots", "通知", "プロファイル", "設定", "browser-back", "browser-forward", "browser-external", "downloads", "browser-menu")
private val PANE_LIST = listOf("pane:", "pane-", "group:", "tab:", "tab-", "terminal-menu")

const val CAT = "吾輩は猫である。"
const val NAMELESS = "名前はまだ無い。"
const val WAIT = 30_000L
private const val FRAME = 16
private const val REACTION_FRAMES = 4
private const val QUIET = 100


abstract class Screens {
    companion object {
        private val savers = Executors.newSingleThreadExecutor()
        private val saving = mutableListOf<Future<*>>()

        private val newProfile by lazy { UUID.randomUUID().toString() }

        @JvmStatic @AfterClass fun everyPictureIsSaved() {
            saving.forEach { it.get() }
            saving.clear()
        }
    }

    protected val runner get() = InstrumentationRegistry.getInstrumentation()
    protected val app get() = runner.targetContext.applicationContext as Application
    protected val prefs get() = app.getSharedPreferences("profiles", 0)
    protected val mine = UUID.randomUUID().toString()
    protected val fresh = object : ExternalResource() {
        override fun before() {
            keepNoTaskSnapshots()
            prefs.edit().putString("current", mine).putString("names", json(mine to "q8ab5n").toString()).commit()
            if (prefs.contains("language")) runner.runOnMainSync { Words.choose(app, "") }
            if (prefs.contains("buttons")) runner.runOnMainSync { Buttons.choose(app, Buttons.STANDARD) }
            Main.holdHttp(true)
            Main.offersAi = false
            Look.still = true
            startFromANewProfile()
            wearTheStandardIcon()
        }
    }

    private fun keepNoTaskSnapshots() {
        val windows = checkNotNull(Class.forName("android.view.WindowManagerGlobal").getMethod("getWindowManagerService").invoke(null))
        windows.javaClass.getMethod("setTaskSnapshotEnabled", Boolean::class.javaPrimitiveType).invoke(windows, false)
    }

    private fun startFromANewProfile() {
        val made = File(app.filesDir, "$newProfile.sqlite3")
        if (!made.exists()) Main.call(made.path, edit("sweep").toString())
        for (part in listOf("", "-wal")) File(made.path + part).takeIf { it.exists() }?.copyTo(File(app.filesDir, "$mine.sqlite3$part"))
    }

    private fun wearTheStandardIcon() {
        val doors = app.packageManager
        val front = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setPackage(app.packageName)
        val worn = doors.queryIntentActivities(front, 0).map { it.activityInfo.name }
        if (worn == listOf("app.malakt.mobile.Home")) return
        for (name in listOf("app.malakt.mobile.Home") + worn) {
            val state = if (name == "app.malakt.mobile.Home") PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED
            doors.setComponentEnabledSetting(ComponentName(app.packageName, name), state, PackageManager.DONT_KILL_APP)
        }
    }

    private val took = object : ExternalResource() {
        protected var name = ""
        protected var since = 0L
        var opened = 0L
        val spent = sortedMapOf<String, Long>()

        fun <T> count(what: String, block: () -> T): T {
            val from = System.nanoTime()
            try { return block() } finally { spent[what] = (spent[what] ?: 0L) + System.nanoTime() - from }
        }

        override fun apply(base: Statement, described: Description): Statement {
            name = described.methodName
            return super.apply(base, described)
        }

        override fun before() {
            since = System.nanoTime()
        }

        override fun after() {
            fun seconds(time: Long) = String.format(Locale.ROOT, "%.2f", time / 1e9)
            val parts = spent.map { (what, time) -> " $what ${seconds(time)}" }.joinToString("")
            runner.sendStatus(0, Bundle().apply { putString(Instrumentation.REPORT_KEY_STREAMRESULT, "\nTook ${seconds(System.nanoTime() - since)} $name opened ${seconds(opened - since)}$parts\n") })
        }
    }
    protected val ui = createAndroidComposeRule<Main>()
    @get:Rule val rules: RuleChain = RuleChain.outerRule(Watch).around(took).around(fresh).around(ui)
    protected val m get() = ui.activity.client

    protected var asked = 0

    @Before fun answerForTheOwner() {
        took.opened = System.nanoTime()
        ui.runOnUiThread {
            ui.activity.owner = {
                asked += 1
                true
            }
        }
    }

    protected fun awaitWindowFocus() = ui.waitUntil(WAIT) {
        ui.runOnUiThread { ui.activity.hasWindowFocus() }
    }

    protected open fun screenshot(): Bitmap {
        awaitWindowFocus()
        val drawn = CountDownLatch(1)
        ui.runOnUiThread {
            ui.activity.window.decorView.viewTreeObserver.registerFrameCommitCallback { drawn.countDown() }
            ui.activity.window.decorView.invalidate()
        }
        drawn.await(5, TimeUnit.SECONDS)
        return runner.uiAutomation.takeScreenshot()
    }

    protected open fun turn() {
        val upright = ui.activity
        runner.runOnMainSync { upright.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE }
        awaitTheScreenMadeAfter(upright)
    }

    private fun awaitTheScreenMadeAfter(earlier: Main) {
        val since = SystemClock.uptimeMillis()
        var made = false
        while (!made) {
            assertTrue("the screen was not made again", SystemClock.uptimeMillis() - since < WAIT)
            Thread.sleep(10)
            runner.runOnMainSync {
                made = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED).any {
                    it is Main && it !== earlier && it.resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
                }
            }
        }
    }

    protected fun services(): List<JSONObject> {
        ready()
        return m.services()
    }

    private fun standing(): String {
        if (m.locked) return "lock"
        val page = if (m.window.menu) "menu" else if (m.window.task.isNotEmpty()) "task" else m.window.place.kind
        return page + (m.layers.stack.lastOrNull()?.let { " > " + if (it is DialogLayer) it.title else "popup" } ?: "")
    }

    protected fun sort(handle: String) = handle.replace(Regex("[0-9A-HJKMNP-TV-Z]{26}|[0-9a-f-]{36}|\\d+"), "#")

    protected fun <T> metered(name: String, work: () -> T): T {
        val at = standing()
        val meter = Meter()
        runner.runOnMainSync { Looper.getMainLooper().setMessageLogging(meter) }
        try { return Watch.tellingWhereItIsStuck(meter, work) } finally {
            runner.runOnMainSync { Looper.getMainLooper().setMessageLogging(null) }
            val after = standing()
            if (meter.worst >= 100) {
                val line = "\nHitch ${meter.worst} ms ${if (at == after) at else "$at to $after"} | ${sort(name)} | ${meter.stops} stops\n"
                runner.sendStatus(0, Bundle().apply { putString(Instrumentation.REPORT_KEY_STREAMRESULT, line) })
            }
        }
    }

    protected fun until(done: () -> Boolean) {
        try {
            ui.waitUntil(WAIT) {
                ui.waitForIdle()
                done()
            }
        } catch (late: ComposeTimeoutException) {
            val faults = ui.onAllNodesWithTag("fault").fetchSemanticsNodes().map { it.config.getOrNull(SemanticsProperties.Text) }
            val tags = ui.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.TestTag)).fetchSemanticsNodes().map { it.config[SemanticsProperties.TestTag] }
            throw AssertionError("${standing()}, ${m.window.place}, $faults, ${m.layers.notice?.text}, $tags", late)
        }
    }

    protected fun ready() = took.count("ready") {
        until { m.locked || m.working == 0 && m.reading == 0 && m.stamp > 0 && m.layers.stack.none { it.leaving } }
        ui.waitForIdle()
    }

    protected fun on(block: Mobile.() -> Unit) {
        ready()
        metered("open") {
            ui.runOnUiThread { m.block() }
            ready()
        }
    }

    protected fun fillsTheWindow() = ui.runOnUiThread {
        val whole = ui.activity.window.decorView
        val content = ui.activity.findViewById<View>(android.R.id.content)
        val corner = IntArray(2).apply { content.getLocationInWindow(this) }
        assertEquals(listOf(0, 0, whole.width, whole.height), corner.toList() + listOf(content.width, content.height))
    }

    protected fun reachesTheEdge(tag: String) =
        assertEquals(ui.activity.window.decorView.height, ui.onNodeWithTag(tag).fetchSemanticsNode().boundsInWindow.bottom.toInt())

    protected fun shown(tag: String) = ui.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()

    protected fun await(tag: String) = until { shown(tag) }

    protected fun shownWhole(vararg words: String) {
        ready()
        for (word in words) {
            val laid = mutableListOf<TextLayoutResult>()
            val nodes = ui.onAllNodes(hasText(word), useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("$word is shown", nodes.isNotEmpty())
            for (node in nodes) node.config.getOrNull(SemanticsActions.GetTextLayoutResult)?.action?.invoke(laid)
            assertTrue("$word is cut", laid.none { text -> (0 until text.lineCount).any(text::isLineEllipsized) })
        }
    }

    protected fun reach(tag: String): SemanticsNodeInteraction {
        ready()
        await(tag)
        val node = ui.onAllNodesWithTag(tag).onFirst()
        bringTheMiddleIn(node)
        ready()
        return node
    }

    private fun bringTheMiddleIn(node: SemanticsNodeInteraction) {
        scrollPastSidewaysParent(node)
        if (runCatching { node.assertIsDisplayed() }.isFailure) node.performScrollTo()
        else if (!node.fetchSemanticsNode().let { it.boundsInWindow.contains(middleOf(it)) }) runCatching { node.performScrollTo() }
        uncover(node)
    }

    private fun scrollPastSidewaysParent(node: SemanticsNodeInteraction) {
        val spot = node.fetchSemanticsNode()
        val parents = generateSequence(spot.parent) { it.parent }
        val nearest = parents.firstOrNull { SemanticsActions.ScrollBy in it.config } ?: return
        if (SemanticsProperties.VerticalScrollAxisRange in nearest.config) return
        val outer = parents.firstOrNull { SemanticsProperties.VerticalScrollAxisRange in it.config } ?: return
        val view = outer.boundsInRoot
        val top = spot.positionInRoot.y
        val bottom = top + spot.size.height
        val down = if (top < view.top) top - view.top else if (bottom > view.bottom) bottom - view.bottom else return
        val reversed = outer.config[SemanticsProperties.VerticalScrollAxisRange].reverseScrolling
        node.onAncestors().filter(SemanticsMatcher.keyIsDefined(SemanticsProperties.VerticalScrollAxisRange)).onFirst()
            .performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, if (reversed) -down else down) }
        ui.waitForIdle()
    }

    private fun middleOf(spot: SemanticsNode) = spot.positionInWindow + Offset(spot.size.width / 2f, spot.size.height / 2f)

    private fun uncover(node: SemanticsNodeInteraction) {
        ui.waitForIdle()
        val own = node.fetchSemanticsNode().config.getOrNull(SemanticsProperties.TestTag)
        fun covering(tag: String) = ui.onAllNodesWithTag(tag).fetchSemanticsNodes().firstOrNull { it.boundsInWindow.contains(middleOf(node.fetchSemanticsNode())) }
        if (own !in setOf("toast", "toast-close") && covering("toast") != null) {
            ui.onNodeWithTag("toast-close").performTouchInput { click() }
            ui.waitForIdle()
        }
        if (own == "fab" || m.layers.stack.isNotEmpty()) return
        val above = covering("fab") ?: return
        val more = middleOf(node.fetchSemanticsNode()).y - above.boundsInWindow.top + above.size.height
        node.onAncestors().filter(SemanticsMatcher.keyIsDefined(SemanticsProperties.VerticalScrollAxisRange)).onFirst()
            .performSemanticsAction(SemanticsActions.ScrollBy) { it(0f, more) }
        ui.waitForIdle()
    }

    protected var typed = false

    private fun keyboardShown() = ui.runOnIdle { ui.activity.window.decorView.rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == true }

    protected fun waitForTheKeyboard(node: SemanticsNodeInteraction) {
        if (!typed) return
        typed = false
        took.count("keyboard") { waitUntilTheKeyboardStands(node) }
    }

    private fun waitUntilTheKeyboardStands(node: SemanticsNodeInteraction) {
        val field = ui.onAllNodes(hasSetTextAction() and isFocused(), true)
        var place = node.fetchSemanticsNode().boundsInWindow
        var since = SystemClock.uptimeMillis()
        until {
            val now = node.fetchSemanticsNode().boundsInWindow
            if (now != place) {
                place = now
                since = SystemClock.uptimeMillis()
            }
            val risen = keyboardShown() == field.fetchSemanticsNodes().isNotEmpty()
            SystemClock.uptimeMillis() - since >= if (risen) 50 else 500
        }
        bringTheMiddleIn(node)
        ready()
    }

    protected fun openPanes(tag: String) {
        ready()
        if (tag == "pane-list" || PANE_LIST.none(tag::startsWith) || ui.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()) return
        if (ui.onAllNodesWithTag("pane-list").fetchSemanticsNodes().isNotEmpty()) tap("pane-list")
    }

    protected fun tap(tag: String) {
        ready()
        if (tag in APP_MENU && ui.onAllNodesWithTag(tag).fetchSemanticsNodes().isEmpty()) tap("app-menu")
        openPanes(tag)
        val node = reach(tag)
        waitForTheKeyboard(node)
        until { SemanticsProperties.Disabled !in node.fetchSemanticsNode().config }
        metered("tap $tag") {
            node.performClick()
            ready()
        }
    }

    protected fun type(tag: String, text: String) {
        reach(tag).performTextReplacement(text)
        typed = true
        ready()
    }

    protected fun theList() = ui.onNode(hasScrollToNodeAction() and hasAnyAncestor(hasTestTag("list")))

    protected fun writeATask(title: String) {
        ready()
        await("list")
        theList().performScrollToNode(hasTestTag("quick-add"))
        type("quick-add", title)
    }

    protected fun name(text: String) {
        type("name", text)
        ui.onNodeWithTag("name").performImeAction()
        ready()
    }

    protected fun mainBot(): String {
        ready()
        return m.base.text("mainBotId")
    }

    protected fun ask(request: JSONObject) = runBlocking { m.send(request) }

    protected fun change(act: String, vararg entries: Pair<String, Any?>): JSONObject {
        val done = ask(edit(act, *entries))
        on { renew() }
        return done
    }

    protected fun moving(work: () -> Unit) {
        fun phone(command: String) = ParcelFileDescriptor.AutoCloseInputStream(runner.uiAutomation.executeShellCommand(command)).use { it.readBytes().decodeToString().trim() }
        val speed = "global animator_duration_scale"
        val before = phone("settings get $speed")
        try {
            phone("settings put $speed 1")
            on { Look.still = false }
            until { !Look.still }
            ready()
            work()
        } finally {
            phone(if (before == "null") "settings delete $speed" else "settings put $speed $before")
        }
    }

    protected fun feels(what: String, tag: String, longest: Int? = null, act: () -> Unit) {
        fun place() = ui.onAllNodesWithTag(tag, true).fetchSemanticsNodes().firstOrNull()?.positionInRoot
        ui.mainClock.autoAdvance = false
        try {
            val before = place()
            act()
            var frames = 0
            while (place() == before) {
                assertTrue("$what: still after $frames frames", frames++ < REACTION_FRAMES)
                ui.mainClock.advanceTimeByFrame()
            }
            if (longest == null) return
            var last = place()
            var spent = 0
            var moved = 0
            while (spent - moved < QUIET) {
                ui.mainClock.advanceTimeByFrame()
                spent += FRAME
                val now = place()
                if (now != last) moved = spent
                last = now
                assertTrue("$what: moving for over $moved ms, limit $longest", moved <= longest + FRAME * REACTION_FRAMES)
            }
        } finally {
            ui.mainClock.autoAdvance = true
        }
    }

    protected fun write(title: String) = change("add_task", "scope" to "unfiled", "title" to title).text("id")

    protected fun setting(id: String) =
        ask(screen("settings", "q" to "")).rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }.first { it.text("id") == id }

    protected fun capture(name: String) = took.count("pictures") {
        ready()
        ui.runOnUiThread { ui.activity.window.insetsController?.hide(WindowInsets.Type.ime()) }
        ui.waitForIdle()
        val (seen, place) = screenshot() to app
        saving += savers.submit { place.openFileOutput("screen-$name.jpg", 0).use { assertTrue(seen.compress(Bitmap.CompressFormat.JPEG, 90, it)) } }
    }

    private fun localCalendars(account: String) = Calendars.CONTENT_URI.buildUpon()
        .appendQueryParameter(CalendarContract.CALLER_IS_SYNCADAPTER, "true")
        .appendQueryParameter(Calendars.ACCOUNT_NAME, account)
        .appendQueryParameter(Calendars.ACCOUNT_TYPE, CalendarContract.ACCOUNT_TYPE_LOCAL)
        .build()

    protected fun dropTheCalendarOfTheApp() {
        app.contentResolver.delete(localCalendars("malakt-mahoz"), "account_name=?", arrayOf("malakt-mahoz"))
    }

    protected fun withCalendar(name: String? = null, block: (String) -> Unit) {
        val resolver = app.contentResolver
        val account = UUID.randomUUID().toString()
        val uri = localCalendars(account)
        dropTheCalendarOfTheApp()
        val calendar = resolver.insert(uri, ContentValues().apply {
            put(Calendars.ACCOUNT_NAME, account)
            put(Calendars.ACCOUNT_TYPE, CalendarContract.ACCOUNT_TYPE_LOCAL)
            put(Calendars.OWNER_ACCOUNT, account)
            put(Calendars.NAME, name ?: account)
            put(Calendars.CALENDAR_DISPLAY_NAME, name ?: account)
            put(Calendars.CALENDAR_COLOR, 0xff487ab1.toInt())
            put(Calendars.CALENDAR_ACCESS_LEVEL, Calendars.CAL_ACCESS_OWNER)
            put(Calendars.CALENDAR_TIME_ZONE, ZoneId.systemDefault().id)
            put(Calendars.VISIBLE, 1)
            put(Calendars.SYNC_EVENTS, 1)
        })!!.lastPathSegment!!
        try { block(calendar) } finally {
            resolver.delete(uri, "_id=? AND account_name=?", arrayOf(calendar, account))
            dropTheCalendarOfTheApp()
        }
    }
}
