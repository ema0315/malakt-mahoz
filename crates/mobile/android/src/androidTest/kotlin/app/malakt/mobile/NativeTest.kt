package app.malakt.mobile

import android.Manifest
import android.app.Activity
import android.app.Application
import android.app.Instrumentation
import android.app.Notification
import android.app.NotificationManager
import android.content.ContentValues
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.os.SystemClock
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.util.Base64
import android.net.Uri
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.inputmethod.EditorInfo
import android.view.inspector.WindowInspector
import android.webkit.WebView
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.AccessibilityAction
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.net.ServerSocket
import java.net.Socket
import java.net.URI
import java.time.LocalDate
import java.time.ZoneId
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import org.junit.rules.RuleChain

private const val CAT = "吾輩は猫である。"
private const val NAMELESS = "名前はまだ無い。"
private const val WAIT = 30_000L
private val LEAVING = setOf("lock-now", "今日")
private val OTHERS = setOf("設定", "メニュー")
private val SOMETIMES = setOf("lock_now", "caught", "custom", "server", "plan", "key", "agent", "effort", "coordinator", "reminders", "catch_os", "AutoLock", "LockedNotices", "AiBrowserLinks", "AiSlackBrowser")

private val Terminal.console get() = pane as Console

open class NativeTest {
    private val runner get() = InstrumentationRegistry.getInstrumentation()
    private val app get() = runner.targetContext.applicationContext as Application
    private val prefs get() = app.getSharedPreferences("profiles", 0)
    private val mine = UUID.randomUUID().toString()
    private val fresh = object : ExternalResource() {
        override fun before() {
            prefs.edit().putString("current", mine).putString("names", json(mine to "q8ab5n").toString()).commit()
            Main.holdHttp(true)
            Main.offersAi = false
        }
    }
    private val ui = createAndroidComposeRule<Main>()
    @get:Rule val rules: RuleChain = RuleChain.outerRule(fresh).around(ui)
    private val m get() = ui.activity.client

    private var asked = 0

    @Before fun answerForTheOwner() = ui.runOnUiThread {
        ui.activity.owner = {
            asked += 1
            true
        }
    }

    private fun awaitWindowFocus() = ui.waitUntil(WAIT) {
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
        ui.runOnUiThread { ui.activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE }
    }

    private fun services(): List<JSONObject> {
        ready()
        return m.services()
    }

    private fun until(done: () -> Boolean) = ui.waitUntil(WAIT) {
        ui.waitForIdle()
        done()
    }

    private fun ready() {
        until { m.locked || m.working == 0 && m.reading == 0 && m.stamp > 0 && m.layers.stack.none { it.leaving } }
        ui.waitForIdle()
    }

    private fun on(block: Mobile.() -> Unit) {
        ready()
        ui.runOnUiThread { m.block() }
        ready()
    }

    private fun fillsTheWindow() = ui.runOnUiThread {
        val whole = ui.activity.window.decorView
        val content = ui.activity.findViewById<View>(android.R.id.content)
        val corner = IntArray(2).apply { content.getLocationInWindow(this) }
        assertEquals(listOf(0, 0, whole.width, whole.height), corner.toList() + listOf(content.width, content.height))
    }

    private fun reachesTheEdge(tag: String) =
        assertEquals(ui.activity.window.decorView.height, ui.onNodeWithTag(tag).fetchSemanticsNode().boundsInWindow.bottom.toInt())

    private fun shown(tag: String) = ui.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()

    private fun await(tag: String) = until { shown(tag) }

    private fun reach(tag: String): SemanticsNodeInteraction {
        ready()
        await(tag)
        val node = ui.onAllNodesWithTag(tag).onFirst()
        if (runCatching { node.assertIsDisplayed() }.isFailure) node.performScrollTo()
        ready()
        return node
    }

    private var typed = false

    private fun waitForTheKeyboard(node: SemanticsNodeInteraction) {
        if (!typed) return
        typed = false
        var place = node.fetchSemanticsNode().boundsInWindow
        var since = SystemClock.uptimeMillis()
        until {
            val now = node.fetchSemanticsNode().boundsInWindow
            if (now != place) {
                place = now
                since = SystemClock.uptimeMillis()
            }
            SystemClock.uptimeMillis() - since >= 500
        }
        if (runCatching { node.assertIsDisplayed() }.isFailure) node.performScrollTo()
        ready()
    }

    private fun tap(tag: String) {
        val node = reach(tag)
        waitForTheKeyboard(node)
        until { SemanticsProperties.Disabled !in node.fetchSemanticsNode().config }
        node.performClick()
        ready()
    }

    private fun type(tag: String, text: String) {
        reach(tag).performTextReplacement(text)
        typed = true
        ready()
    }

    private fun name(text: String) {
        type("name", text)
        ui.onNodeWithTag("name").performImeAction()
        ready()
    }

    private fun ask(request: JSONObject) = runBlocking { m.send(request) }

    private fun change(act: String, vararg entries: Pair<String, Any?>): JSONObject {
        val done = ask(edit(act, *entries))
        on { renew() }
        return done
    }

    private fun write(title: String) = change("add_task", "scope" to "unfiled", "title" to title).text("id")

    private fun setting(id: String) =
        ask(screen("settings", "q" to "")).rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }.first { it.text("id") == id }

    private fun capture(name: String) {
        ready()
        ui.runOnUiThread { ui.activity.window.insetsController?.hide(WindowInsets.Type.ime()) }
        ui.waitForIdle()
        app.openFileOutput("screen-$name.png", 0).use { assertTrue(screenshot().compress(Bitmap.CompressFormat.PNG, 100, it)) }
    }

    @Test fun aTaskStaysAfterTheScreenIsMadeAgain() {
        tap("メニュー")
        tap("ワークスペースを追加")
        name("t9xw4d")
        val space = m.shell.rows("workspaces").single { it.text("name") == "t9xw4d" }.text("id")
        capture("menu")
        tap("space:$space")
        type("quick-add", CAT)
        tap("quick-submit")
        ui.onAllNodesWithText(CAT, useUnmergedTree = true).onFirst().performClick()
        ready()
        val id = m.window.task
        tap("p-status")
        tap("menu:進行中")
        ui.onNodeWithTag("description").performScrollTo()
        tap("description")
        type("composer", "# $NAMELESS")
        tap("description-save")
        capture("task")
        ui.activityRule.scenario.recreate()
        ready()
        assertEquals(id, m.window.task)
        fillsTheWindow()
        val task = ask(screen("task", "id" to id))
        assertEquals("進行中", task.obj("status").text("label"))
        assertEquals("# $NAMELESS", task.text("description"))
        ui.onAllNodesWithText(NAMELESS).onFirst().assertExists()
        tap("detail-close")
        capture("list")
        tap("プロファイル")
        capture("profile")
    }

    @Test fun halfWrittenTextStaysWithItsProfile() {
        on { window.go(Place("bot", base.text("mainBotId"))) }
        type("message", NAMELESS)
        ui.activityRule.scenario.recreate()
        ready()
        ui.onNodeWithTag("message").assertTextContains(NAMELESS)
        on { background() }
        assertTrue(NAMELESS in File(app.noBackupFilesDir, "texts-$mine.json").readText())
        on { addProfile() }
        on { window.go(Place("bot", base.text("mainBotId"))) }
        ui.onNode(hasText(NAMELESS)).assertDoesNotExist()
        on { selectProfile(mine) }
        on { window.go(Place("bot", base.text("mainBotId"))) }
        ui.onNodeWithTag("message").assertTextContains(NAMELESS)
    }

    @Test fun tabsComeBackInTheirOrderWithNamesAndFilters() {
        write(CAT)
        on {
            window.go(Place("list", "all"))
            window.ask("all", json("q" to "吾輩"))
            window.terminal.console.fill("tasks")
            shortcut(keyText("新しいタブ"))
        }
        type("pane-search", "タイマー")
        ui.onNodeWithTag("menu:ホーム").assertDoesNotExist()
        tap("dialog-close")
        assertEquals(1, m.windows.size)
        assertEquals("tasks", m.window.terminal.console.input.text)
        on { pickPane() }
        capture("pane-picker")
        tap("menu:タイマー")
        until { m.windows.size == 2 && m.window.place.kind == "timer" }
        ui.onNodeWithTag("tab:0").performTouchInput { longClick() }
        tap("menu:名前を変更")
        name("d3nx8b")
        assertEquals("d3nx8b", m.windows[0].name)
        on { naming = "tab:${windows[0].key}" }
        name("")
        assertEquals("", m.windows[0].name)
        on { naming = "tab:${windows[0].key}" }
        name("k7vq2m")
        on { moveWindow(1, 0) }
        capture("tabs")
        ui.runOnUiThread {
            val again = Mobile(app)
            assertEquals(listOf("timer", "list"), again.windows.map { it.place.kind })
            assertEquals(0, again.active)
            val list = again.windows[1]
            assertEquals("k7vq2m", list.name)
            assertEquals("吾輩", list.query("all").text("q"))
            assertEquals(listOf(Place()), list.back)
            assertEquals("", list.terminal.console.input.text)
        }
        tap("tab-close:0")
        assertEquals(Place("list", "all"), m.window.place)
        ui.onAllNodesWithText(CAT).onFirst().assertExists()
    }

    private fun hold(tag: String) {
        ui.onNodeWithTag(tag).performTouchInput { longClick() }
        ui.waitForIdle()
    }

    @Test fun terminalsAreGatheredInAGroupAndClosedTogether() {
        on { window.go(Place("terminal")) }
        tap("pane-add")
        tap("pane-add")
        val terminal = m.window.terminal
        val (first, second, third) = terminal.panes.map { it.id }
        hold("pane:0")
        tap("menu:新しいグループに追加")
        name("k7vq2m")
        assertEquals("k7vq2m", terminal.strip.groups.single().text("name"))
        hold("pane:2")
        tap("menu:グループに追加")
        tap("menu:k7vq2m")
        assertEquals(listOf(first, third, second), terminal.panes.map { it.id })
        assertEquals(third, terminal.pane.id)
        capture("terminal-group")
        val group = terminal.strip.groups.single().getInt("id")
        hold("group:$group")
        tap("menu:色")
        tap("menu:青緑")
        assertEquals("teal", terminal.strip.groups.single().text("color"))
        tap("group:$group")
        assertEquals(second, terminal.pane.id)
        ui.onNodeWithTag("pane:0").assertDoesNotExist()
        ui.onNodeWithTag("group-count:$group", useUnmergedTree = true).assertExists()
        capture("terminal-group-folded")
        on { shortcut(keyText("次のターミナル")) }
        assertEquals(second, terminal.pane.id)
        tap("group:$group")
        hold("pane:0")
        tap("menu:グループから外す")
        assertEquals(listOf(third), terminal.strip.groups.single().strings("tabs"))
        hold("group:$group")
        tap("menu:グループを閉じる")
        assertEquals(setOf(first, second), terminal.panes.map { it.id }.toSet())
        assertTrue(terminal.strip.groups.isEmpty())
        hold("pane:0")
        tap("menu:新しいグループに追加")
        name("w3p8zd")
        hold("group:1")
        tap("menu:グループを解除")
        assertTrue(terminal.strip.groups.isEmpty() && terminal.panes.size == 2)
    }

    @Test fun aClosedTerminalWaitsInTheBackground() {
        on { window.go(Place("terminal")) }
        ui.onNodeWithTag("pane-background").assertDoesNotExist()
        type("terminal-input", "tasks")
        tap("terminal-run")
        val terminal = m.window.terminal
        until { !terminal.console.busy }
        val kept = terminal.pane
        tap("pane-add")
        tap("pane-close:0")
        assertEquals(listOf(kept), terminal.background.toList())
        tap("pane-background")
        capture("terminal-background")
        tap("background:0")
        assertTrue(terminal.pane === kept && terminal.background.isEmpty())
        tap("pane-close:1")
        tap("pane-background")
        tap("background-end:0")
        assertTrue(terminal.background.isEmpty() && terminal.panes.size == 1)
        ui.onNodeWithTag("pane-background").assertDoesNotExist()
    }

    @Test fun browserTabsKeepTheirGroupAfterTheAppIsOpenedAgain() {
        on {
            window.go(Place("browser"))
            addWindow(Place("browser"))
            addWindow(Place("timer"))
        }
        hold("tab:2")
        ui.onNodeWithTag("menu:新しいグループに追加").assertDoesNotExist()
        on { layers.closeMenus() }
        hold("tab:0")
        tap("menu:新しいグループに追加")
        name("k7vq2m")
        on { strip.run(json("strip" to "join", "tab" to windows[1].key, "group" to 1)) }
        capture("browser-group")
        ui.runOnUiThread {
            val again = Mobile(app)
            val group = again.strip.groups.single()
            assertEquals("k7vq2m", group.text("name"))
            assertEquals(again.windows.take(2).map { it.key }, group.strings("tabs"))
        }
        hold("group:1")
        tap("menu:グループを閉じる")
        assertEquals(listOf("timer"), m.windows.map { it.place.kind })
    }

    @Test fun downloadsAreListedRemovedAndCleared() {
        on { window.go(Place("browser")) }
        ui.onNodeWithTag("downloads").assertDoesNotExist()
        val file = written("k92c.txt") { it.write(NAMELESS.toByteArray()) }
        val url = "https://q7xk2mvp.example/k92c"
        on {
            for (name in listOf("k92c.txt", "w3p8.txt", "m4x7.txt")) {
                val id = fetched.run(profile, "start", "url" to url, "name" to name)
                if (name != "m4x7.txt") fetched.run(profile, "done", "id" to id, "name" to name, "size" to 2048, "place" to if (id == 1) file.toString() else "content://q7xk2mvp.example/w3p8")
                else fetched.run(profile, "failed", "id" to id, "why" to NAMELESS)
            }
        }
        tap("downloads")
        until { ui.onAllNodesWithText("ファイルが見つかりません", useUnmergedTree = true).fetchSemanticsNodes().size == 1 }
        ui.onAllNodesWithText(NAMELESS, useUnmergedTree = true).onFirst().assertIsDisplayed()
        capture("downloads")
        hold("download:3")
        tap("menu:リンクをコピー")
        ui.runOnUiThread { assertEquals(url, m.clipboard()) }
        tap("downloads")
        tap("download-remove:2")
        assertEquals(listOf(3, 1), m.fetched.items(m.profile).map { it.getInt("id") })
        assertEquals(m.fetched.items(m.profile).size, Fetched(m.prefs).items(m.profile).size)
        tap("downloads-settings")
        await("download-folder")
        tap("dialog-close")
        tap("downloads")
        tap("downloads-clear")
        assertTrue(m.fetched.items(m.profile).isEmpty())
        app.contentResolver.openInputStream(file)!!.use { assertEquals(NAMELESS, it.readBytes().decodeToString()) }
    }

    @Test fun theSearchFieldNarrowsTheList() {
        write(CAT)
        write(NAMELESS)
        on { window.go(Place("list", "all")) }
        type("list-search", "吾輩")
        ui.onNodeWithTag("list-search").performImeAction()
        ui.onNodeWithTag("list-search").assertIsNotFocused()
        until { ui.onAllNodesWithText(NAMELESS, useUnmergedTree = true).fetchSemanticsNodes().isEmpty() }
        ui.onAllNodesWithText(CAT, useUnmergedTree = true).onFirst().assertExists()
        assertEquals("吾輩", m.window.query("all").text("q"))
        capture("search")
    }

    @Test fun aPartOfTheDescriptionGetsAComment() {
        val task = write(CAT)
        change("description", "id" to task, "text" to NAMELESS)
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        reach("description-quote")
        ui.onAllNodesWithText(NAMELESS).onFirst().performTouchInput { longClick(center.copy(x = 30f)) }
        tap("description-quote")
        val quote = m.window.composing(task).quote
        assertTrue(quote, quote.isNotEmpty() && quote in NAMELESS)
        type("composer", CAT)
        tap("comment-send")
        until { m.window.composing(task).quote.isEmpty() }
        val thread = ask(screen("task", "id" to task)).rows("timeline").single { it.text("kind") == "thread" }
        assertEquals(quote, thread.obj("anchor").text("text"))
        capture("quote")
    }

    @Test fun romajiSuggestsABotWithAKanaName() {
        val bot = change("new_bot").text("id")
        change("rename_bot", "id" to bot, "text" to "えて")
        val task = write(CAT)
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        type("composer", "@e")
        capture("mention")
        tap("mention:えて")
        assertEquals("@えて ", m.drafts["comment:$task"])
    }

    @Test fun aTaskOpensATerminalOfItsOwn() {
        val task = write(CAT)
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        tap("task-terminal")
        assertEquals(Place("terminal"), m.window.place)
        assertEquals(listOf(task), m.window.terminal.panes.map { (it as Console).task })
        ui.onAllNodesWithText(CAT).onFirst().assertExists()
    }

    @Test fun aFailedCheckKeepsItsReasonUntilItIsClosed() {
        on {
            window.go(Place("bot", base.text("mainBotId")))
            check()
        }
        fun last() = ask(screen("runs")).rows("rows").first()
        await("run-failed")
        val id = last().text("id")
        ui.onNodeWithTag("run:$id").performClick()
        await("run-lines")
        assertEquals(2, ui.onAllNodesWithText("GitHub に接続していません").fetchSemanticsNodes().size)
        capture("run-failed")
        val task = write(CAT)
        on { run { send(native("run_failed", "kind" to "arrange", "tasks" to listOf(task), "why" to "名前はまだ無い。")); load() } }
        until { ui.onAllNodesWithTag("run-failed").fetchSemanticsNodes().size == 2 }
        on { act("theme", "value" to "dark") }
        capture("runs-failed-dark")
        val other = last().text("id")
        ui.onNodeWithTag("run-close:$other").performClick()
        until { ui.onAllNodesWithTag("run-failed").fetchSemanticsNodes().size == 1 }
        assertEquals(id, ask(screen("runs")).rows("rows")[1].text("id"))
        ui.onNodeWithTag("run-close:$id").performClick()
        until { !shown("run-failed") }
        tap("chat-menu")
        tap("menu:AI の実行履歴")
        await("run:$other")
        ui.onNodeWithTag("run:$id").performClick()
        await("run-lines")
        capture("runs-dark")
        ui.onNodeWithTag("run-task:$other").performClick()
        until { m.window.task == task }
    }

    @Test fun whatTheAiDidToATaskIsShownAndUndone() {
        val task = write(CAT)
        fun percent() = ask(screen("task", "id" to task)).rows("props").first { it.text("kind") == "percent" }.optInt("value")
        change("put", "kind" to "settings", "id" to "", "key" to "AiTrack", "value" to true)
        answering("refuse")
        change("comment", "id" to task, "body" to NAMELESS, "review" to false)
        on {
            window.go(Place("list", "all"))
            window.task = task
            arrange(task, true)
        }
        await("arrange-again")
        ui.onNodeWithContentDescription("もう一度更新する").assertExists()
        capture("track-failed")
        answering("track")
        tap("arrange-again")
        until { percent() == 60 }
        await("tracked-undo")
        ui.onNodeWithTag("tracked-undo").assertContentDescriptionEquals("AI の更新（0% → 60%・進行中）を元に戻す")
        tap("ai-log")
        capture("track-done")
        tap("tracked-undo")
        until { percent() == 0 }
        until { !shown("tracked-undo") }
    }

    @Test fun aListIsTurnedUpsideDownAndPickedWhole() {
        write("b8nq3v")
        write("c5drx9")
        on {
            window.go(Place("list", "all"))
            window.ask("all", json("sort" to 4))
        }
        fun titles() = ask(screen("list", "scope" to "all").merged(m.window.query("all"))).rows("rows").map { it.text("title") }.filter { it in setOf("b8nq3v", "c5drx9") }
        assertEquals(listOf("b8nq3v", "c5drx9"), titles())
        if (ui.onAllNodesWithTag("filter:sort", true).fetchSemanticsNodes().isEmpty()) tap("filters")
        tap("filter:sort")
        capture("sort-menu")
        tap("menu:降順")
        until { titles() == listOf("c5drx9", "b8nq3v") }
        on { window.picked.add(ask(screen("list", "scope" to "all")).strings("visible").first()) }
        tap("pick-all")
        capture("pick-all")
        assertEquals(ask(screen("list", "scope" to "all")).strings("visible").toSet(), m.window.picked.toSet())
    }

    @Test fun aColumnIsHiddenFromItsCellAndTheNewestCommentOpensFromTheList() {
        val task = write(CAT)
        val comment = change("comment", "id" to task, "body" to NAMELESS).text("id")
        on { window.go(Place("list", "all")) }
        reach("due:$task").performTouchInput { longClick() }
        await("menu:この列を隠す")
        capture("column-menu")
        tap("menu:この列を隠す")
        until { !shown("due:$task") }
        assertTrue(shown("status:$task"))
        ui.onNodeWithTag("comments:$task").assertContentDescriptionEquals("最新のコメントを開く")
        tap("comments:$task")
        until { m.window.task == task && m.window.comment == comment }
        ui.onAllNodesWithText(NAMELESS).onFirst().assertExists()
        tap("detail-close")
        if (!shown("filter:sort")) tap("filters")
        tap("filter:sort")
        tap("menu:列")
        tap("menu:期限")
        until { shown("due:$task") }
        val review = change("comment", "id" to task, "body" to "q7xk2m", "review" to true).text("id")
        change("resolve_comment", "id" to review, "on" to true)
        tap("comments:$task")
        until { m.window.comment == review && ui.onAllNodesWithText("q7xk2m").fetchSemanticsNodes().isNotEmpty() }
        await("reply:$review")
    }

    @Test fun theOrderToTheAiOfARepeatedTaskIsRemoved() {
        val task = write(CAT)
        change("date", "id" to task, "field" to "due", "value" to "2030-01-07")
        val menu = ask(screen("menu", "of" to "repeat", "id" to task)).rows("items")
        val rule = menu.first { it.has("act") && !it.optBoolean("checked") }.obj("act")
        change("repeat", "id" to task, "rule" to rule.obj("rule"))
        change("repeat_ai", "id" to task, "text" to NAMELESS)
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        reach("p-repeat_ai-remove").assertContentDescriptionEquals("AI への指示を外す")
        capture("repeat-ai")
        tap("p-repeat_ai-remove")
        until { ask(screen("task", "id" to task)).rows("props").first { it.text("id") == "repeat_ai" }.text("text").isEmpty() }
        until { !shown("p-repeat_ai-remove") }
    }

    @Test fun aWorkspaceAndACommentAreAttachedToAMessageAndRemoved() {
        val space = change("new_workspace").text("id")
        val task = write(CAT)
        val comment = "malakt-mahoz://comment/" + change("comment", "id" to task, "body" to NAMELESS).text("id")
        val place = "malakt-mahoz://workspace/$space"
        val menu = ask(screen("menu", "of" to "workspace", "id" to space)).rows("items")
        on { go(menu.first { it.text("name") == "AI bot に添える" }.obj("go")) }
        await("drop:$place")
        type("message", "q7xk2m $comment")
        await("drop:$comment")
        val talk = m.talk(m.base.text("mainBotId"))
        assertEquals("q7xk2m", m.drafts[talk.draft])
        capture("attached")
        on {
            drafts.save()
            drafts.load(profile)
        }
        assertEquals(listOf(place, comment), talk.about.map { it.text("url") })
        assertEquals("q7xk2m", m.drafts[talk.draft])
        ui.onNodeWithTag("drop:$place").assertContentDescriptionEquals("ワークスペースを外す")
        ui.onNodeWithTag("drop:$comment").assertContentDescriptionEquals("コメントを外す")
        tap("drop:$place")
        tap("drop:$comment")
        until { talk.about.isEmpty() }
        ui.onNodeWithTag("bot-pill").assertContentDescriptionEquals("bot を選ぶ")
    }

    @Test fun whatWasUndoneIsDoneAgainFromTheMenu() {
        val task = write(CAT)
        fun title() = ask(screen("task", "id" to task)).text("title")
        change("title", "id" to task, "text" to NAMELESS)
        on { undo() }
        until { title() == CAT }
        on { headerMenu(androidx.compose.ui.geometry.Rect.Zero) }
        capture("redo-menu")
        tap("menu:やり直す")
        until { title() == NAMELESS }
    }

    @Test fun pluginsAndCommandsRunAndTicketsFinishTasks() {
        val task = write(CAT)
        on { settings("Plugins") }
        tap("plugin-switch:bundled")
        tap("plugin-approve")
        until { ask(screen("task", "id" to task)).rows("plugins").isNotEmpty() }
        capture("plugins")
        assertEquals("copy", ask(screen("task", "id" to task)).rows("plugins").first().rows("actions").first().text("id"))
        assertTrue("task-markdown__checklist" in ask(native("console", "line" to "tools")).text("output"))
        change("subtask", "id" to task, "text" to NAMELESS)
        on {
            layers.clear()
            window.go(Place("list", "all"))
        }
        until { ui.onAllNodes(hasText("サブタスク", substring = true), true).fetchSemanticsNodes().any { "0/1" in it.config[SemanticsProperties.Text].joinToString() } }
        capture("columns")
        on {
            layers.clear()
            window.go(Place("terminal"))
        }
        type("terminal-input", "tasks | grep 吾輩")
        tap("terminal-run")
        until { !m.window.terminal.console.busy }
        val printed = m.window.terminal.console.output
        assertTrue(printed, "吾輩" in printed.substringAfter('\n'))
        capture("terminal")
        type("terminal-input", "gh --version")
        tap("terminal-run")
        until { !m.window.terminal.pane.busy && "gh version" in m.window.terminal.console.output }
        val made = ask(native("console", "line" to "add 吾輩")).text("created")
        val issued = JSONObject(ask(native("console", "line" to "issue_ticket ${json("task_id" to made)}")).text("output")).getString("ticket")
        assertTrue("吾輩" in ask(native("console", "line" to "ticket $issued")).text("output"))
        ask(native("console", "line" to "redeem $issued --message $NAMELESS"))
        assertEquals("completed", ask(screen("task", "id" to made)).obj("status").text("id"))
    }

    @Test fun aBotAnswersAndItsChatsAreKept() {
        tap("メニュー")
        tap("bot を追加")
        name("h6zm9r")
        val bot = m.shell.rows("bots").single { it.text("name") == "h6zm9r" }.text("id")
        change("put", "kind" to "bot", "id" to bot, "key" to "instructions", "value" to NAMELESS)
        change("put", "kind" to "bot", "id" to bot, "key" to "background", "value" to "fade:#303054,#627ba1 sparkle:#ffeecc,shape=star,count=18")
        val look = ask(screen("talk", "bot" to bot)).obj("look").rows("layers")
        assertEquals("fade", look.first().text("kind"))
        assertEquals("backdrop/star", look.last().text("shape"))
        val still = answering("cat")
        assertEquals(listOf("xn3v7k"), ask(native("models", "values" to still.json())).rows("models").map { it.text("id") })
        on { openChat(bot) }
        type("message", NAMELESS)
        tap("送信")
        until { !m.talk(bot).running }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        assertEquals("", m.talk(bot).fault)
        capture("chat")
        val kept = m.talk(bot).id
        tap("新しいチャット")
        tap("会話の一覧")
        capture("chats")
        tap("chat:$kept")
        until { m.talk(bot).id == kept }
        change("put", "kind" to "settings", "id" to "", "key" to "AiAutoRun", "value" to true)
        reach("auto")
        val bar = listOf("会話の一覧", "bot-pill", "auto", "新しいチャット", "chat-menu").map { ui.onNodeWithTag(it).fetchSemanticsNode().boundsInRoot }
        bar.zipWithNext { left, right -> assertTrue("$bar", left.right <= right.left) }
        change("put", "kind" to "settings", "id" to "", "key" to "AiAutoRun", "value" to false)
        val routine = change("make", "kind" to "routine", "workspace" to null).text("id")
        for ((key, value) in listOf("bot" to bot, "name" to "t4hz9w", "prompt" to NAMELESS, "enabled" to false)) change("put", "kind" to "routine", "id" to routine, "key" to key, "value" to value)
        on { automation("routine", "") }
        tap("routine-run:$routine")
        until { !m.talk(bot).running && m.talk(bot).id !in listOf("", kept) }
        assertEquals("", m.talk(bot).fault)
        val told = m.talk(bot).history.map { it.text("kind") to it.text("text") }
        assertEquals(listOf("note" to "ルーティン「t4hz9w」", "bot" to CAT), told.filter { it.first != "time" })
    }

    @Test fun aPluginThatFailsLeavesTheTasksOpen() {
        write(CAT)
        val folder = File(app.cacheDir, "q7xk2mvp").apply { mkdirs() }
        File(folder, "plugin.toml").writeText(
            """
            id = "q7xk2mvp"
            name = "t4hz9w"
            version = "1.0.0"
            api = 1
            description = "$NAMELESS"
            permissions = ["read"]
            [[fields]]
            id = "x9d3"
            title = "k7vq2m"
            [[columns]]
            id = "p4yn"
            title = "w8dk3r"
            """.trimIndent(),
        )
        File(folder, "plugin.wasm").writeBytes(Base64.decode("AGFzbQEAAAABBQFgAAF/AwIBAAcSAgZjb2x1bW4AAAVmaWVsZAAACgUBAwAACw==", Base64.DEFAULT))
        val made = ask(native("plugin", "command" to "install", "values" to json("path" to folder.path))).rows("packages").first { it.text("name") == "t4hz9w" }
        ask(native("plugin", "command" to "enable", "values" to json("id" to made.text("id"))))
        on { renew() }
        open("Plugins", "plugin-menu:${made.text("id")}")
        tap("plugin-menu:${made.text("id")}")
        tap("menu:詳細")
        await("plugin-about")
        ui.onNode(hasText(NAMELESS) and hasAnyAncestor(hasTestTag("plugin-about")), true).assertExists()
        ui.onNode(hasText(made.text("folder")) and hasAnyAncestor(hasTestTag("plugin-about")), true).assertExists()
        capture("plugin-about")
        on { layers.clear() }
        on { window.go(Place("list", "all")) }
        await("list-faults")
        ui.onNode(hasText("「w8dk3r」を作れませんでした", substring = true), true).assertExists()
        capture("fault-list")
        ui.onAllNodesWithText(CAT, useUnmergedTree = true).onFirst().performClick()
        reach("field-fault")
        ui.onNodeWithTag("description").assertExists()
        capture("fault-detail")
    }

    @Test fun whatWasDeletedOrChangedComesBack() {
        val bot = change("new_bot").text("id")
        change("rename_bot", "id" to bot, "text" to "h6zm9r")
        fun bots() = m.shell.rows("bots").map { it.text("id") }
        on { act("delete_bot", "id" to bot) }
        until { bot !in bots() }
        capture("deleted")
        tap("undo")
        until { bot in bots() }
        val task = write(CAT)
        val note = File(app.cacheDir, "g3k4v.txt").apply { writeText(NAMELESS) }
        val file = ask(native("attach", "id" to task, "path" to note.path, "schedule" to false)).text("id")
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        fun files() = ask(screen("task", "id" to task)).rows("files").map { it.text("id") }
        tap("file-delete:g3k4v.txt")
        until { files().isEmpty() }
        tap("undo")
        until { files() == listOf(file) }
        fun status() = ask(screen("task", "id" to task)).obj("status").text("label")
        val before = status()
        tap("p-status")
        tap("menu:進行中")
        until { status() == "進行中" }
        on { layers.hush() }
        ui.onNodeWithTag("title").performTouchInput { longClick() }
        tap("menu:元に戻す")
        until { status() == before }
        on { act("status", "id" to task, "status" to "in_process") }
        on { shortcut(keyText("元に戻す")) }
        until { status() == before }
    }

    @Test fun aPictureOfATaskOpensInAnotherApp() {
        val task = write(CAT)
        val picture = File(app.cacheDir, "m5r8xc.png").apply {
            outputStream().use { Bitmap.createBitmap(320, 200, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF2A7F8E.toInt()) }.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
        val file = ask(native("attach", "id" to task, "path" to picture.path, "schedule" to false)).text("id")
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        reach("picture:$file")
        val chooser = InstrumentationRegistry.getInstrumentation().addMonitor(IntentFilter(Intent.ACTION_CHOOSER), null, true)
        hold("picture:$file")
        tap("menu:ほかのアプリで開く")
        until { chooser.hits == 1 }
        InstrumentationRegistry.getInstrumentation().removeMonitor(chooser)
    }

    @Test fun aKindThatIsAlwaysAllowedDoesNotAllowAnother() {
        answering("echo")
        val tasks = listOf(CAT, NAMELESS).map(::write)
        val other = change("new_bot").text("id")
        on { window.go(Place("bot", base.text("mainBotId"))) }
        val talk = m.talk(m.base.text("mainBotId"))
        fun ask(tool: String, id: String) {
            type("message", json("tool" to tool, "args" to json("id" to id)).toString())
            tap("送信")
        }
        fun left() = ask(screen("list", "scope" to "all")).rows("rows").map { it.text("id") }
        ask("delete_task", tasks[0])
        await("pc-ask")
        assertTrue(tasks[0] in left())
        capture("confirm")
        tap("pc-always")
        until { !talk.running && tasks[0] !in left() }
        fun answered() {
            assertEquals("", talk.fault)
            assertEquals("bot", talk.history.last().text("kind"))
        }
        answered()
        ask("delete_task", tasks[1])
        until { !talk.running && tasks[1] !in left() }
        answered()
        ask("delete_ai_bot", other)
        await("pc-ask")
        assertTrue(m.shell.rows("bots").any { it.text("id") == other })
        tap("pc-deny")
        until { !talk.running && talk.asks == null }
        answered()
        assertTrue(m.shell.rows("bots").any { it.text("id") == other })
    }

    private fun answering(how: String): Connection {
        val service = services().first { it.text("id") == "custom" }
        val still = Connection("https://r5mt28.example/$how", "default", provider = "custom")
        on {
            wanted = "custom"
            keep(service, still)
        }
        return still
    }

    @Test fun aMessageIsRewrittenInItsBubbleAndTheReadingPlaceIsKept() {
        answering("react")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        await("message")
        for (text in listOf("q7xk2m", "k92cvb")) say(bot, List(24) { text }.joinToString("\n"))
        ui.onNodeWithTag("history").performScrollToIndex(0)
        await("to-bottom")
        capture("to-bottom")
        val chat = m.talk(bot).id
        on { openChat(m.bot(bot)!!.text("id")) ; talk(bot).open("") }
        until { m.talk(bot).id != chat }
        on { openChat(bot, chat) }
        await("to-bottom")
        ui.onAllNodesWithTag("said-me").onFirst().assertTextContains("q7xk2m", substring = true)
        tap("to-bottom")
        until { !shown("to-bottom") }
        ui.onNodeWithTag("history").performScrollToIndex(0)
        await("to-bottom")
        ui.onAllNodesWithTag("said-me").onFirst().performTouchInput { longClick(centerRight - Offset(8f, 0f)) }
        tap("menu:編集")
        await("rewrite")
        capture("rewrite")
        tap("rewrite-cancel")
        until { !shown("rewrite") }
        ui.onAllNodesWithTag("said-me").onFirst().performTouchInput { longClick(centerRight - Offset(8f, 0f)) }
        tap("menu:編集")
        type("rewrite", CAT)
        tap("rewrite-done")
        until { !m.talk(bot).running && m.talk(bot).history.any { it.text("text") == CAT && it.optBoolean("edited") } }
        assertEquals("", m.talk(bot).fault)
        val said = m.talk(bot).history.filter { it.text("kind") == "me" }.map { it.text("text") }
        assertEquals(2, said.size)
        assertEquals(CAT, said.first())
        ui.onNodeWithTag("history").performScrollToIndex(0)
        capture("rewritten")
    }

    @Test fun aMessageHasItsOwnThreadBesideTheChat() {
        answering("cat")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        await("message")
        say(bot, "q7xk2m")
        val talk = m.talk(bot)
        val before = talk.history.size
        ui.onAllNodesWithTag("said-bot").onFirst().performTouchInput { longClick(center) }
        tap("menu:スレッド")
        await("thread-root")
        capture("thread-new")
        val inside = hasAnyAncestor(hasTestTag("thread"))
        ui.onNode(hasTestTag("message") and inside).performTextInput("k92cvb")
        ui.onNode(hasTestTag("送信") and inside).performClick()
        val thread = m.thread(talk, talk.branch!!, m.window)
        until { !thread.running && thread.history.any { it.text("text") == "k92cvb" } }
        assertEquals("", thread.fault)
        until { !talk.history.last().isNull("thread") }
        capture("thread")
        tap("thread-close")
        until { !shown("thread") }
        assertEquals(before, talk.history.size)
        ui.onNodeWithText("2 件の返信", useUnmergedTree = true).assertExists()
        capture("thread-mark")
        on { act("theme", "value" to "dark") }
        tap("thread:${talk.history.last().getInt("at")}")
        await("thread-root")
        ui.onNode(hasText("k92cvb") and inside, useUnmergedTree = true).assertExists()
        capture("thread-dark")
    }

    private fun say(bot: String, text: String) {
        type("message", text)
        tap("送信")
        until { !m.talk(bot).running }
        assertEquals("", m.talk(bot).fault)
    }

    @Test fun whatIsBeingWrittenIsStillThereAfterTheLock() {
        val space = change("new_workspace").text("id")
        on { spaceSettings(space) }
        type("説明の雛形", CAT)
        on {
            authentication = mine to true
            verified(true)
        }
        on { lock() }
        ui.onNodeWithTag("unlock").assertIsDisplayed()
        ui.onNode(hasText(CAT)).assertDoesNotExist()
        ui.onNodeWithTag("app-mark", true).assertExists()
        capture("lock-mark")
        on {
            authentication = mine to null
            verified(true)
        }
        ui.onNodeWithTag("説明の雛形").assertTextContains(CAT)
        tap("保存")
        until { m.layers.stack.isEmpty() }
        assertEquals(CAT, ask(screen("space", "id" to space)).text("description"))
    }

    @Test fun aModelIsChosenForOneChatAndGoesToTheJobsOfItsBot() {
        answering("cat")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        say(bot, NAMELESS)
        val first = m.talk(bot).id
        assertEquals("default", m.ownChoices().map(bot)["model"])
        on { talk(bot).choose("model" to "xn3v7k") }
        assertEquals("xn3v7k", m.ownChoices().map(bot)["model"])
        tap("新しいチャット")
        say(bot, NAMELESS)
        val second = m.talk(bot).id
        assertNotEquals(first, second)
        on { talk(bot).choose("model" to "default") }
        on { talk(bot).open(first) }
        until { m.talk(bot).history.isNotEmpty() }
        assertEquals("xn3v7k", m.talk(bot).served().model)
        on { talk(bot).open(second) }
        until { m.talk(bot).id == second && m.talk(bot).history.isNotEmpty() }
        assertEquals("default", m.talk(bot).served().model)
        val earlier = "talk.$mine.$bot.$second"
        prefs.edit().putString(earlier, json("model" to "xn3v7k").toString()).commit()
        on { m.run { m.load() } }
        until { m.talk(bot).served().model == "xn3v7k" && !prefs.contains(earlier) }
    }

    @Test fun theChatOpenedLastStaysWhenAnEarlierOneIsReadLate() {
        answering("cat")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        say(bot, NAMELESS)
        val first = m.talk(bot).id
        tap("新しいチャット")
        say(bot, NAMELESS)
        val second = m.talk(bot).id
        val seen = mutableListOf<String>()
        on {
            val talk = talk(bot)
            talk.open(first)
            talk.open(second)
            scope.launch { snapshotFlow { talk.id }.collect { seen += it } }
        }
        until { m.talk(bot).history.isNotEmpty() }
        ui.waitForIdle()
        assertEquals(listOf(second), seen)
    }

    @Test fun whatTheTerminalPrintedIsCopiedAndCleared() {
        on { window.go(Place("terminal")) }
        ui.onNodeWithTag("terminal-menu").assertDoesNotExist()
        type("terminal-input", "echo $NAMELESS")
        tap("terminal-run")
        until { NAMELESS in m.window.terminal.console.output.substringAfter('\n', "") }
        tap("terminal-menu")
        tap("menu:出力をコピー")
        ui.runOnUiThread { assertEquals(m.window.terminal.console.output, m.clipboard()) }
        tap("terminal-menu")
        tap("menu:画面を消す")
        until { m.window.terminal.console.empty && !shown("terminal-menu") }
    }

    @Test fun closingATaskKeepsTheTitleBeingWritten() {
        val task = write(CAT)
        on { window.task = task }
        tap("detail-title")
        type("title-input", NAMELESS)
        tap("detail-close")
        until { ask(screen("task", "id" to task)).text("title") == NAMELESS }
    }

    @Test fun aWideScreenShowsTheListAndTheTaskSideBySide() {
        val task = write(CAT)
        open("Layout", "setting:Layouts")
        tap("layout:three")
        on { layers.clear() }
        turn()
        ready()
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        for (column in listOf("column-menu", "column-list", "column-task")) ui.onNodeWithTag(column).assertIsDisplayed()
        capture("columns")
        tap("detail-close")
        ui.onNodeWithTag("column-task").assertDoesNotExist()
    }

    @Test fun removingAKeyLeavesTheServiceAndItsModel() {
        val service = services().first { it.text("id") == "openai" }
        on { keep(service, Connection.make(service).copy(model = "z8c5rt", token = "z42jq6")) }
        open("Ai", "key-delete")
        tap("key-delete")
        until { runCatching { m.connections.read(mine) }.getOrNull()?.token == "" }
        assertEquals("z8c5rt", m.connections.read(mine)?.model)
        ui.activityRule.scenario.recreate()
        ready()
        assertEquals(listOf("openai", "z8c5rt"), Seat(m).served().let { listOf(it.id, it.model) })
    }

    @Test fun whatWasBeingWrittenInAnEarlierVersionGoesOn() {
        fun draft(kind: String, name: String) = json(
            "source" to json("kind" to kind, "id" to null, "title" to "を追加", "values" to json(name to "", "description" to ""), "fields" to listOf(json("id" to name, "name" to "名前", "choices" to emptyList<Any>()))),
            "values" to json(name to CAT, "description" to NAMELESS),
        )
        File(app.noBackupFilesDir, "drafts-$mine.json").writeText(listOf(draft("task", "title"), draft("workspace", "name"), draft("bot", "name")).toString())
        on { drafts.load(mine) }
        tap("メニュー")
        tap("書きかけ")
        await("draft-go:2")
        capture("unfinished")
        tap("draft-drop:2")
        tap("draft-go:0")
        until { m.window.task.isNotEmpty() }
        val task = ask(screen("task", "id" to m.window.task))
        assertEquals(listOf(CAT, NAMELESS), listOf(task.text("title"), task.text("description")))
        tap("detail-close")
        tap("メニュー")
        tap("書きかけ")
        tap("draft-go:0")
        until { m.window.place.kind == "list" }
        assertEquals(CAT, m.space(m.window.place.id)?.text("name"))
        assertTrue(m.drafts.left.isEmpty())
        on { drafts.load(mine) }
        assertTrue(m.drafts.left.isEmpty())
    }

    @Test fun aPaneOpensInTheWindowInUse() {
        on { pickPane() }
        type("pane-search", "ブラウザ")
        ui.onNodeWithTag("menu:ブラウザ").performTouchInput { longClick() }
        capture("pane-menu")
        tap("menu:今のウィンドウで開く")
        assertEquals(listOf("browser"), m.windows.map { it.place.kind })
        on { pickPane() }
        type("pane-search", "会話の一覧")
        tap("menu:会話の一覧")
        assertEquals(listOf("browser", "chats"), m.windows.map { it.place.kind })
        on { pickPane() }
        ui.onNodeWithTag("menu:会話の一覧").performTouchInput { longClick() }
        tap("menu:新しいウィンドウで開く")
        assertEquals(listOf("browser", "chats", "chats"), m.windows.map { it.place.kind })
        await("chats")
        capture("chats-pane")
    }

    @Test fun theNameOfTheAppIsShownInTheMenu() {
        change("put", "kind" to "settings", "id" to "", "key" to "AppName", "value" to "j4f9qs")
        tap("メニュー")
        ui.onNodeWithText("j4f9qs").assertIsDisplayed()
    }

    @Test fun theChosenIconIsWornOnTheHomeScreen() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val front = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setPackage(app.packageName)
        fun worn() = app.packageManager.queryIntentActivities(front, 0).map { it.activityInfo.name.substringAfterLast('.') }
        assertEquals(listOf("Home"), worn())
        on { settings("App") }
        tap("app-icon")
        tap("app-icon:star")
        ui.waitUntil(WAIT) { worn() == listOf("home_star_standard") }
        capture("app-icon")
        tap("color:teal")
        ui.waitUntil(WAIT) { worn() == listOf("home_star_teal") }
        tap("app-icon:")
        ui.waitUntil(WAIT) { worn() == listOf("Home") }
    }

    @Test fun conditionsOfTheListStayInTheNextWorkspace() {
        val space = change("new_workspace").text("id")
        on { window.go(Place("list", "all")) }
        type("list-search", "吾輩")
        on { window.ask("all", json("sort" to 2, "tab" to "closed", "limit" to 120)) }
        tap("メニュー")
        tap("space:$space")
        ui.onNodeWithTag("list-search").assertTextContains("吾輩")
        assertEquals(listOf("吾輩", 2, "closed"), m.window.query(space).let { listOf(it.text("q"), it.optInt("sort"), it.text("tab")) })
        assertFalse(m.window.query(space).has("limit"))
        type("list-search", CAT)
        on { back() }
        ui.onNodeWithTag("list-search").assertTextContains(CAT)
    }

    @Test fun aWorkspaceDeletedWhileItIsOpenGoesBackToTheHome() {
        val above = change("new_workspace").text("id")
        val space = change("new_workspace", "parent" to above).text("id")
        on { window.go(Place("list", space)); window.go(Place("list", "all")); window.go(Place("list", space)) }
        ui.waitUntil(WAIT) { ui.onAllNodesWithTag("list").fetchSemanticsNodes().isNotEmpty() }
        on { window.menu = true }
        change("delete_workspace", "id" to above)
        until { m.window.place == Place() }
        assertEquals(listOf(Place(), Place("list", "all")), m.window.back)
        assertTrue(m.window.menu)
        ui.waitForIdle()
        assertNull(m.layers.notice)
    }

    @Test fun workspaceCardsOfTheHomeHaveTheSameRoomOnBothSides() {
        val space = change("new_workspace").text("id")
        on { window.go(Place()) }
        await("card:$space")
        val room = ui.onNodeWithTag("shell").fetchSemanticsNode().boundsInRoot
        val card = ui.onNodeWithTag("card:$space").fetchSemanticsNode().boundsInRoot
        assertEquals(card.left - room.left, room.right - card.right, 2f)
        capture("home-spaces")
    }

    @Test fun searchAndOrderOfAnEarlierVersionAreKept() {
        val old = json("current" to json("tab" to "tasks"), "workspace" to "unfiled", "query" to "吾輩", "filter" to "finished", "order" to "new", "back" to emptyList<Any>(), "ahead" to emptyList<Any>())
        val window = Window().restore(old)
        assertEquals(Place("list", "unfiled"), window.place)
        assertEquals(listOf("吾輩", "closed", 2), window.query("unfiled").let { listOf(it.text("q"), it.text("tab"), it.optInt("sort")) })
    }

    @Test fun pagesAndDialogsFollowTheFinger() {
        on { window.go(Place("timer")) }
        val page = ui.onNodeWithTag("title", true)
        ui.onNodeWithTag("shell").performTouchInput {
            down(center)
            repeat(5) { moveBy(Offset(width * .1f, 0f)) }
        }
        ui.waitForIdle()
        assertEquals("timer", m.window.place.kind)
        val room = ui.onNodeWithTag("shell").fetchSemanticsNode().boundsInRoot
        val before = ui.onNodeWithTag("beside", true).fetchSemanticsNode().boundsInRoot
        assertTrue("$before beside the finger in $room", before.right > room.width * .4f && before.right < room.width * .6f)
        capture("pull-back")
        ui.onNodeWithTag("shell").performTouchInput {
            repeat(4) { moveBy(Offset(width * -.1f, 0f), 100) }
            advanceEventTime(300)
            up()
        }
        ready()
        assertEquals("timer", m.window.place.kind)
        page.assertTextContains("タイマー")
        ui.onNodeWithTag("shell").performTouchInput { swipe(center, center + Offset(width * .4f, 0f), 600) }
        until { m.window.place == Place() }
        on { settings() }
        await("dialog-title")
        ui.onNodeWithTag("dialog-title").performTouchInput { swipe(center, center + Offset(0f, 40.dp.toPx()), 1500) }
        ready()
        assertEquals(1, m.layers.stack.size)
        ui.onNodeWithTag("dialog-title").performTouchInput {
            down(center)
            repeat(5) { moveBy(Offset(0f, 40.dp.toPx()), 60) }
        }
        capture("pull-down")
        ui.onNodeWithTag("dialog-title").performTouchInput { up() }
        until { m.layers.stack.isEmpty() }
    }

    @Test fun aPullThatIsLetGoChangesNothing() {
        on { window.go(Place("list", "all")) }
        type("quick-add", CAT)
        tap("quick-submit")
        ready()
        on { window.restore(json("place" to Place("list", "all").json(), "back" to listOf(Place("list", "unfiled").json(), Place("artifact", "q7xk2mvp").json(), Place("list", "m5zx82").json()))) }
        val pick = SemanticsMatcher("task to pick") { it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith("pick:") == true }
        until { ui.onAllNodes(pick, true).fetchSemanticsNodes().isNotEmpty() }
        tap(ui.onAllNodes(pick, true).onFirst().fetchSemanticsNode().config[SemanticsProperties.TestTag])
        val picked = m.window.picked.toList()
        assertEquals(1, picked.size)
        val short = {
            ui.onNodeWithTag("shell").performTouchInput {
                down(center)
                repeat(4) { moveBy(Offset(width * .1f, 0f), 60) }
            }
            ready()
            ui.onNodeWithTag("shell").performTouchInput {
                repeat(3) { moveBy(Offset(width * -.1f, 0f), 100) }
                advanceEventTime(300)
                up()
            }
            ready()
        }
        short()
        assertEquals(picked, m.window.picked.toList())
        on { window.restore(json("place" to Place("list", "all").json(), "back" to listOf(Place("artifact", "q7xk2mvp").json()))) }
        short()
        assertEquals(listOf(Place("artifact", "q7xk2mvp")), m.window.back)
        assertEquals(Place("list", "all"), m.window.place)
    }

    @Test fun menuListsTheWindows() {
        on {
            addWindow(Place("list", "all"))
            window.name = "k92cvb"
            window.ask("all", json("q" to "吾輩"))
            window.menu = true
        }
        ui.onNodeWithTag("window-place:1", true).assertTextContains("すべてのタスク · 吾輩")
        capture("menu-windows")
        tap("window:0")
        until { m.active == 0 && !m.window.menu }
        on { window.menu = true }
        ui.onNodeWithTag("window:0").performTouchInput { longClick() }
        tap("menu:下へ移動")
        assertEquals(listOf("list", "home"), m.windows.map { it.place.kind })
        assertEquals(1, m.active)
        ui.onNodeWithTag("window:0").performTouchInput { longClick() }
        tap("menu:複製")
        until { m.windows.size == 3 && m.active == 1 && !m.window.menu }
        assertEquals("吾輩", m.window.query("all").text("q"))
        on { window.menu = true }
        tap("window-close:1")
        until { m.windows.size == 2 && m.window.menu }
        tap("window-close:0")
        until { m.windows.size == 1 && m.window.menu }
        ui.onNodeWithTag("window-close:0").assertDoesNotExist()
        tap("window-new")
        tap("menu:タイマー")
        until { m.windows.size == 2 && m.window.place.kind == "timer" }
    }

    @Test fun swipesOpenTheMenuAndGoForward() {
        on { window.go(Place("timer")) }
        on { back() }
        assertEquals("home", m.window.place.kind)
        ui.onNodeWithTag("home").performTouchInput { swipeLeft() }
        until { m.window.place.kind == "timer" }
        on { back() }
        ui.onNodeWithTag("home").performTouchInput { swipeRight() }
        until { m.window.menu }
        await("menu-page")
        ready()
        ui.onNodeWithTag("menu-page").performTouchInput { swipeLeft() }
        until { !m.window.menu }
    }

    @Test fun theTabInUseIsReadAloud() {
        on { addWindow(Place("timer")) }
        ui.onNodeWithTag("tab:1").assertIsSelected()
        ui.onNodeWithTag("tab:0").assertIsNotSelected()
        tap("メニュー")
        ui.onNodeWithTag("ホーム").assertIsNotSelected()
        on { fail(NAMELESS) }
        ui.onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion)).assertExists()
    }

    @Test fun onlyTheServiceTheModelAndTheEffortAreBelowTheMessage() {
        answering("cat")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        ui.onNodeWithTag("service").assertIsDisplayed()
        ui.onNodeWithTag("model").assertIsDisplayed()
        ui.onNodeWithTag("allow").assertDoesNotExist()
        ui.onNodeWithTag("pc").assertDoesNotExist()
        say(bot, NAMELESS)
    }

    @Test fun aMessageSentWhileTheBotThinksJoinsItsAnswer() {
        ready()
        stage("hold")
        answering("hold")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        val talk = m.talk(bot)
        until { talk.form != null }
        type("message", CAT)
        tap("送信")
        until { talk.writing == "名前は" }
        assertTrue(shown("停止") && !shown("送信"))
        for (text in listOf("どこで生れたか", "見当がつかぬ")) {
            type("message", text)
            await("送信")
            assertFalse(shown("停止"))
            tap("送信")
            await("停止")
            until { talk.rows.any { it.text("text") == text && it.optJSONObject("wait")?.rows("acts").orEmpty().isNotEmpty() } && talk.later.isEmpty() }
        }
        assertEquals("", talk.fault)
        capture("chat-waiting")
        val last = talk.rows.last { it.text("kind") == "me" }
        on { talk.waiting(last, "cancel") }
        until { talk.rows.none { it.text("text") == "見当がつかぬ" } }
        tap("waiting-now")
        until { talk.rows.any { it.text("text") == "どこで生れたか" && it.optJSONObject("wait") == null } && talk.running }
        until { talk.rows.last().text("kind") == "bot" }
        capture("chat-sent-now")
        tap("新しいチャット")
        until { m.talk(bot) !== talk && m.talk(bot).form != null }
        assertTrue(talk.running)
        on { openChat(bot, talk.id) }
        assertSame(talk, m.talk(bot))
        type("message", "見当がつかぬ")
        tap("送信")
        until { talk.rows.any { it.optJSONObject("wait") != null } }
        stage("go")
        until { !talk.running }
        assertEquals("", talk.fault)
        assertTrue(talk.later.isEmpty() && talk.rows.isEmpty())
        assertEquals(listOf(CAT, "どこで生れたか", "見当がつかぬ"), talk.history.filter { it.text("kind") == "me" }.map { it.text("text") })
        assertTrue(talk.history.any { it.text("kind") == "note" && it.text("text").startsWith("中止しました") })
        capture("chat-joined")
    }

    private fun written(name: String, write: (java.io.OutputStream) -> Unit): Uri {
        val file = File(ui.activity.cacheDir, name)
        file.outputStream().use(write)
        return Uri.fromFile(file)
    }

    @Test fun picturesAndFilesAreSentWithAMessage() {
        ready()
        answering("cat")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        val talk = m.talk(bot)
        until { talk.form != null }
        tap("ファイルを添付")
        await("menu:写真")
        capture("attach-menu")
        ui.onNodeWithTag("menu:ファイル").assertExists()
        on { layers.clear() }
        val picture = written("q7xk2m.png") { out ->
            val image = android.graphics.Bitmap.createBitmap(320, 200, android.graphics.Bitmap.Config.ARGB_8888)
            image.eraseColor(0xFF2A7F8E.toInt())
            image.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, out)
        }
        val text = written("w8dk3r.txt") { it.write("名前はまだ無い。".toByteArray()) }
        val extra = written("p4r7wd.txt") { it.write("とんと見当がつかぬ".toByteArray()) }
        say(bot, CAT)
        val kept = talk.id
        on { talk.attach(listOf(text)) }
        until { talk.files.singleOrNull()?.part != null }
        on { m.startChat(bot) }
        until { talk.form != null && talk.id != kept }
        assertTrue(talk.files.isEmpty())
        on { talk.attach(listOf(picture, text, extra)) }
        until { talk.files.size == 3 && talk.files.all { it.part != null } }
        ui.onAllNodesWithTag("ファイルを外す").onLast().performClick()
        until { talk.files.size == 2 }
        on { m.openChat(bot, kept) }
        until { talk.form != null && talk.id == kept }
        assertEquals("w8dk3r.txt", talk.files.single().name)
        on { talk.drop(talk.files.single()) }
        on { m.startChat(bot) }
        until { talk.form != null && talk.id != kept }
        assertEquals(2, talk.files.size)
        await("file:q7xk2m.png")
        capture("attached")
        say(bot, CAT)
        assertEquals("", talk.fault)
        assertTrue(talk.files.isEmpty())
        await("file:w8dk3r.txt")
        val row = talk.history.first { it.text("kind") == "files" }
        assertEquals(listOf("q7xk2m.png", "w8dk3r.txt"), row.rows("rows").map { it.text("name") })
        capture("attached-sent")
        on { act("theme", "value" to "dark") }
        stage("hold")
        answering("hold")
        type("message", CAT)
        tap("送信")
        until { talk.writing == "名前は" }
        on { talk.attach(listOf(text)) }
        until { talk.files.singleOrNull()?.part != null }
        tap("送信")
        until { talk.rows.any { it.rows("files").isNotEmpty() } }
        capture("attached-waiting-dark")
        stage("go")
        until { !talk.running }
        assertEquals(2, talk.history.count { it.text("kind") == "files" })
    }

    @Test fun anotherRequestSentWhileTheBotThinksIsAnsweredInItsOwnThread() {
        ready()
        stage("hold")
        answering("hold")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        val talk = m.talk(bot)
        until { talk.form != null }
        type("message", CAT)
        tap("送信")
        until { talk.writing == "名前は" }
        type("message", "ニャーニャー泣いて")
        tap("送信")
        await("waiting-thread")
        await("tray")
        ui.onNodeWithTag("apart:${m.talks.values.first { it.thread?.chat == talk.id }.id}").assertExists()
        val thread = m.talks.values.first { it.thread?.chat == talk.id }
        until { thread.writing == "名前は" }
        type("message", "見当がつかぬ")
        tap("送信")
        await("waiting-parallel")
        capture("chat-parallel")
        on { act("theme", "value" to "dark") }
        await("waiting-parallel")
        capture("chat-parallel-dark")
        tap("waiting-parallel")
        until { m.talks.values.count { it.thread?.chat == talk.id && it.running } == 2 }
        val moved = talk.rows.last { it.text("text") == "見当がつかぬ" }
        on { talk.waiting(moved, "back") }
        until { m.talks.values.count { it.thread?.chat == talk.id && it.running } == 1 }
        tap("waiting-thread")
        await("thread")
        until { ui.onAllNodes(hasText("ニャーニャー泣いて") and hasAnyAncestor(hasTestTag("thread"))).fetchSemanticsNodes().size == 1 }
        assertFalse(shown("thread-root"))
        capture("chat-parallel-thread")
        stage("go")
        until { !thread.running && !talk.running }
        assertEquals("", talk.fault + thread.fault)
        tap("thread-close")
        until { talk.history.any { it.text("text") == "ニャーニャー泣いて" && it.optJSONObject("thread") != null } }
        assertEquals(listOf(CAT, "ニャーニャー泣いて", "見当がつかぬ"), talk.history.filter { it.text("kind") == "me" }.map { it.text("text") })
        capture("chat-parallel-done")
    }

    @Test fun anAnswerIsShownWhileItIsWritten() {
        ready()
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        val talk = m.talk(bot)
        until { talk.form != null }
        for (text in listOf("名前は", "**名前は**まだ無い。")) {
            on { talk.writing = text }
            until { ui.onAllNodes(hasText(text.replace("*", "")) and hasAnyAncestor(hasTestTag("said-bot")), true).fetchSemanticsNodes().isNotEmpty() }
        }
        capture("writing")
        on { talk.writing = "" }
        until { !shown("said-bot") }
    }

    @Test fun anAccountThatWasSignedOutAsksToSignInAgain() {
        ready()
        val account = services().first { it.text("kind") == "plan" }
        ui.runOnIdle {
            val store = m.connections
            val plan = Connection.make(account)
            store.savePlan(m.profile, json("secret" to json("client_id" to "k5w9rd", "refresh_token" to "p7c4hn").toString()))
            assertTrue(m.ready(account, plan))
            assertEquals("ChatGPT", m.plan.account)
            store.savePlan(m.profile, json("secret" to """{"client_id":"k5w9rd","refresh_token":null}"""))
            assertFalse(m.ready(account, plan))
            assertNull(m.plan.account)
            store.write("plan.${m.profile}", null)
        }
    }

    @Test fun aJobSignsInOnlyTheBotsOnThePlan() {
        ready()
        val plan = json("provider" to "chatgpt", "endpoint" to planEndpoint, "model" to "xn3v7k", "token" to "")
        val own = json("provider" to "openai", "endpoint" to planEndpoint, "model" to "xn3v7k", "token" to "fx52zk")
        val job = native("job", "values" to own.with("bots" to json("r5mt28" to plan, "k92cvb" to own).toString()))
        val sent = m.signed(job, "d5jg7r").getJSONObject("values")
        val bots = JSONObject(sent.text("bots"))
        assertEquals("fx52zk", sent.text("token"))
        assertEquals("d5jg7r", bots.getJSONObject("r5mt28").text("token"))
        assertEquals(own.toString(), bots.getJSONObject("k92cvb").toString())
        assertEquals("d5jg7r", m.signed(native("ask", "values" to plan), "d5jg7r").getJSONObject("values").text("token"))
    }

    @Test fun aJobOnAnotherServiceGoesOnWithoutTheAccountOfThePlan() {
        ready()
        assertNull(m.connections.plan(m.profile))
        val plan = json("provider" to "chatgpt", "endpoint" to planEndpoint, "model" to "xn3v7k", "token" to "")
        val own = json("provider" to "openai", "endpoint" to planEndpoint, "model" to "xn3v7k", "token" to "fx52zk")
        val bots = json("r5mt28" to plan, "k92cvb" to own).toString()
        assertTrue(ask(native("job", "command" to "settings", "values" to own.with("bots" to bots))).has("auto"))
        val needed = assertThrows(IllegalStateException::class.java) { ask(native("job", "command" to "settings", "values" to plan)) }
        assertEquals("ChatGPT にサインインしていません", needed.message)
    }

    @Test fun aChatShowsPartsToSelect() {
        answering("cat")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        say(bot, NAMELESS)
        ui.onAllNodesWithTag("said-bot").onFirst().performTouchInput { longClick(centerLeft + Offset(8f, 0f)) }
        tap("menu:一部を選択")
        await("selectable")
        ui.onNode(hasText(CAT) and hasAnyAncestor(hasTestTag("selectable")), true).assertIsDisplayed()
        capture("select")
        on { layers.clear() }
    }

    @Test fun aBotOffersChoicesAndMovesTheScreen() {
        answering("offer")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        say(bot, CAT)
        val talk = m.talk(bot)
        await("choice:見当がつかぬ")
        assertEquals(listOf("time", "me", "tools", "bot", "choices"), talk.history.map { it.text("kind") })
        capture("offer")
        tap("choice:見当がつかぬ")
        until { m.window.place.kind != "bot" }
        capture("moved")
        until { !talk.running && talk.history.last().text("kind") == "choices" }
        assertEquals("", talk.fault)
        on { openChat(bot) }
        await("message")
        capture("offer-after")
    }

    @Test fun aBotNarrowsTheListOpensADialogAndChangesItsModel() {
        answering("offer")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        val talk = m.talk(bot)
        say(bot, "ニャーニャー泣いて")
        until { m.layers.open && !talk.running }
        assertEquals("", talk.fault)
        assertEquals(Place("list", "all"), m.window.place)
        assertEquals(1, m.window.query("all").getInt("priority"))
        assertEquals("xn3v7k", talk.served().model)
        capture("bot-dialog")
        on { layers.clear() }
    }

    @Test fun aModelTheBotChoseStaysWhenTheAnswerIsStopped() {
        answering("offer")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        val talk = m.talk(bot)
        stage("hold")
        try {
            type("message", "ニャーニャー泣いて")
            tap("送信")
            until { m.layers.open }
            assertTrue(talk.running)
            on { talk.stop() }
        } finally { stage("go") }
        until { !talk.running }
        assertEquals("xn3v7k", talk.served().model)
    }

    @Test fun aDialogTheBotOpensWithALockWaitsForTheOwner() {
        answering("offer")
        val bot = m.base.text("mainBotId")
        on {
            authentication = mine to true
            verified(true)
            openChat(bot)
        }
        say(bot, "書生という")
        until { m.locked && !m.talk(bot).running }
        assertFalse(m.layers.open)
        unlock()
        until { m.layers.open }
    }

    @Test fun aPluginTheBotTurnsOnWaitsForTheUser() {
        answering("offer")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        say(bot, "薄暗い")
        await("plugin-approve")
        val on = { ask(native("plugin", "command" to "list", "values" to json())).rows("packages").first { it.text("id") == "bundled" }.optBoolean("enabled") }
        assertFalse(on())
        tap("plugin-approve")
        until { on() }
    }

    @Test fun aBotMovesOnlyTheWindowItWasAskedIn() {
        answering("offer")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        say(bot, CAT)
        val talk = m.talk(bot)
        tap("choice:見当がつかぬ")
        on { addWindow(Place("timer")) }
        until { m.windows.first().place == Place("list", "all") }
        until { !talk.running }
        assertEquals(Place("timer"), m.window.place)
    }

    @Test fun twoSettingsOfAModelChangedTogetherBothStay() {
        answering("cat")
        lateinit var served: Served
        on {
            served = Seat(this).served()
            listModels(served.own, true)
        }
        until { m.listed(served.own)?.busy == false }
        val knobs = listOf("q7xk2m", "t4hz9w").map { json("id" to it, "value" to "b8nq3v") }
        on {
            listed(served.own)!!.knobs = mapOf(served.model to knobs)
            for (knob in knobs) tune(served, knob.text("id"), "c5drx9")
        }
        until { m.knobs(served).all { it.text("value") == "c5drx9" } }
    }

    @Test fun reactionsOfTheBotAndTheUserAreShownAndKept() {
        answering("react")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        say(bot, CAT)
        val talk = m.talk(bot)
        fun said(kind: String) = talk.history.filter { it.text("kind") == kind }
        await("reaction:👍")
        assertEquals(1, said("me").size)
        assertEquals(0, said("bot").size)
        capture("reaction")
        answering("cat")
        ui.onAllNodesWithTag("said-me").onFirst().performTouchInput { longClick(centerRight - Offset(8f, 0f)) }
        tap("menu:リアクションを付ける")
        await("react:👍")
        capture("reactions")
        type("pick-search", CAT)
        until { ui.onAllNodesWithText("見つかりません").fetchSemanticsNodes().isNotEmpty() }
        type("pick-search", "いいね")
        until { !shown("react:🎉") }
        tap("react:👍")
        until { said("me").single().rows("reactions").single().optBoolean("both") }
        capture("reaction-both")
        tap("reaction:👍")
        until { !said("me").single().rows("reactions").single().optBoolean("both") }
        say(bot, NAMELESS)
        assertEquals(CAT, said("bot").single().text("text"))
        ui.onAllNodesWithTag("said-bot").onFirst().performTouchInput { longClick(centerLeft + Offset(8f, 0f)) }
        tap("menu:リアクションを付ける")
        tap("react:🎉")
        await("reaction:🎉")
        until { !talk.running && said("bot").size == 2 }
        capture("reaction-heard")
        val chat = talk.id
        on { talk.open("") }
        until { talk.history.isEmpty() }
        on { talk.open(chat) }
        await("reaction:👍")
        await("reaction:🎉")
        tap("reaction:🎉")
        until { !shown("reaction:🎉") }
    }

    @Test fun servicesAreFoundByTheirGroup() {
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        tap("service")
        val (group, rows) = services().groupBy { it.text("group") }.entries.first { (name, rows) -> rows.none { name in it.text("name") } }
        type("pick-search", group)
        for (row in rows) ui.onNodeWithTag("service:${row.text("id")}").assertExists()
        capture("service-group")
    }

    @Test fun updatesShowTheVersionAndTheSwitchIsKept() {
        open("Update", "app-version")
        ui.onNodeWithTag("app-version", true).assertTextEquals(m.base.obj("jobs").text("version"))
        tap("switch:AutoUpdate")
        until { m.base.obj("jobs").optBoolean("refresh") }
        ui.onNodeWithTag("switch:AutoUpdate").assertIsOn()
        capture("update")
    }

    @Test fun aNoticeOfAPageIsCaughtWhileTheSettingIsOn() {
        val rule = change("make", "kind" to "catch", "workspace" to null).text("id")
        for ((key, value) in listOf("name" to "p2syj7", "app" to "q7xk2mvp.example", "enabled" to true)) change("put", "kind" to "catch", "id" to rule, "key" to key, "value" to value)
        val said = "notice:${json("title" to CAT, "body" to NAMELESS)}"
        on { hear("q7xk2mvp.example", said) }
        assertTrue(ask(screen("caught")).rows("rows").isEmpty())
        open("AiCatch", "switch:AiCatchBrowser")
        tap("switch:AiCatchBrowser")
        until { "const ON = true;" in m.base.obj("jobs").text("notices") }
        on { hear("q7xk2mvp.example", said) }
        until { ask(screen("caught")).rows("rows").singleOrNull()?.text("title") == CAT }
        tap("caught:${ask(screen("caught")).rows("rows").single().text("id")}")
        until { m.window.place.kind == "bot" && CAT in m.drafts["chat:${m.base.text("mainBotId")}"] }
    }

    @Test fun onlyThePageItselfSendsItsNoticesToTheApp() {
        val rule = change("make", "kind" to "catch", "workspace" to null).text("id")
        for ((key, value) in listOf("name" to "p2syj7", "app" to "q7xk2mvp.example", "enabled" to true)) change("put", "kind" to "catch", "id" to rule, "key" to key, "value" to value)
        ring("q7xk2mvp.example", false)
        assertTrue(ask(screen("caught")).rows("rows").isEmpty())
        open("AiCatch", "switch:AiCatchBrowser")
        tap("switch:AiCatchBrowser")
        until { "const ON = true;" in m.base.obj("jobs").text("notices") }
        ring("q5m38g.example", true)
        until { ask(screen("caught")).rows("rows").isNotEmpty() }
        ring("q7xk2mvp.example", true)
        until { ask(screen("caught")).rows("rows").any { it.optBoolean("held") } }
        val caught = ask(screen("caught")).rows("rows").map { listOf(it.text("app"), it.text("title"), it.text("body"), it.optBoolean("held")) }
        assertEquals(setOf(listOf("q7xk2mvp.example", CAT, NAMELESS, true), listOf("q5m38g.example", CAT, NAMELESS, false)), caught.toSet())
        assertEquals(2, caught.size)
    }

    private fun ring(host: String, on: Boolean) {
        val html = runner.context.assets.open("notice.html").use { it.readBytes().decodeToString() }
        lateinit var web: WebView
        on {
            window.menu = false
            window.go(Place("browser"))
        }
        until { m.base.obj("jobs").text("notices").contains("const ON = $on;") }
        until {
            var found: WebView? = null
            ui.runOnUiThread {
                val browsing = browsing(ui.activity, m.window)
                found = browsing.web.takeIf { browsing.watched == m.base.obj("jobs").text("notices") }
            }
            found?.also { web = it } != null
        }
        ui.runOnUiThread { web.loadDataWithBaseURL("https://$host/", html, "text/html", "utf-8", "https://$host/") }
        until { ui.runOnUiThread<Boolean> { web.title == "m5zx82" && web.progress == 100 && Uri.parse(web.url).host == host } }
        ui.runOnUiThread { web.evaluateJavascript("ring()", null) }
        until { ui.runOnUiThread<Boolean> { web.title == "q5m38g" } }
    }

    @Test fun duePlansReturnAfterARestart() {
        ready()
        val at = System.currentTimeMillis() / 1000 + 86_400
        Alerts.apply(app, mine, listOf(json("id" to "p6u4l1", "at" to at, "title" to CAT)))
        val restart = Intent(Intent.ACTION_BOOT_COMPLETED)
        app.getSharedPreferences("alerts", 0).edit().remove(mine).commit()
        RestartAlarms().onReceive(app, restart)
        assertTrue(app.getSharedPreferences("alerts", 0).getStringSet(mine, emptySet())!!.isEmpty())
        prefs.edit().putBoolean("alerts.$mine", true).commit()
        RestartAlarms().onReceive(app, restart)
        assertEquals(setOf("$mine.p6u4l1"), app.getSharedPreferences("alerts", 0).getStringSet(mine, emptySet()))
        Alerts.apply(app, mine, emptyList())
    }

    @Test fun servicesAndKeysStaySealedPerProfile() {
        ready()
        val services = services()
        val standard = services.first { it.text("id") == "openai" }
        val account = services.first { it.text("kind") == "plan" }
        ui.runOnIdle {
            val store = m.connections
            val api = Connection.make(standard).copy(token = "z42jq6")
            store.choose("ws7a4k", services, api)
            assertEquals(api, store.read("ws7a4k"))
            assertNull(store.read("y7q352"))
            val plan = Connection.make(account)
            assertTrue(plan.plan && plan.token.isEmpty() && plan.model.isNotEmpty())
            store.savePlan("ws7a4k", json("secret" to "v5d4mb"))
            store.choose("ws7a4k", services, plan)
            assertEquals(plan, store.read("ws7a4k"))
            assertEquals(api, store.option("ws7a4k", "openai", services))
            assertEquals("v5d4mb", store.read("plan.ws7a4k")?.token)
            val remote = Connection("https://rj5h92.example/r6sq5b", "default", "yx7q6k")
            store.write("st6kw7", remote)
            assertEquals(remote, store.read("st6kw7"))
            assertFalse(prefs.all.values.any { "z42jq6" in it.toString() || "v5d4mb" in it.toString() || "yx7q6k" in it.toString() })
            for (name in listOf("ws7a4k", "option.openai.ws7a4k", "plan.ws7a4k", "st6kw7")) store.write(name, null)
            assertNull(store.read("ws7a4k"))
        }
    }

    @Test fun searchingModelsOnlyOffersKnownChoices() {
        on { settings("AiModel") }
        tap("service")
        tap("service:openai")
        val before = Seat(m).served().model
        tap("model")
        type("pick-search", "q8y3pv")
        ui.onNodeWithTag("model:typed").assertDoesNotExist()
        ui.onNodeWithText("見つかりません").assertExists()
        assertEquals(before, Seat(m).served().model)
    }

    @Test fun aLocalServerIsSearchedAndChosen() {
        on { settings("AiModel") }
        tap("service")
        tap("service:local")
        await("server-fault")
        ui.onNodeWithTag("server-fault", true).assertTextContains("手元に AI のサーバーが見つかりません", substring = true)
        capture("server-none")
        type("server-url", "https://r5mt28.example/q7xk2m")
        ui.onNodeWithTag("server-url").performImeAction()
        await("server:http://w8r3kd.example:1234")
        capture("server-found")
        tap("server:http://w8r3kd.example:1234")
        until { Seat(m).served().own.endpoint == "http://w8r3kd.example:1234" }
    }

    @Test fun settingsAreKeptAndEveryPageOpens() {
        on { settings() }
        val pages = ask(screen("settings", "q" to "")).rows("pages").map { it.text("id") }
        assertEquals(11, pages.size)
        for (page in pages) {
            tap("page-nav:$page")
            capture("settings-$page")
        }
        on { layers.clear() }
        on { settings("Appearance") }
        await("settings")
        ui.onNodeWithTag("settings").performScrollToNode(hasTestTag("card:Theme") or hasTestTag("setting:Themes"))
        tap("theme-save")
        name("f8x2kw")
        val saved = setting("Themes").rows("choices").single { it.optBoolean("own") }
        assertEquals("f8x2kw", saved.text("name"))
        tap("theme-remove:${saved.text("id")}")
        tap("confirm")
        assertTrue(setting("Themes").rows("choices").none { it.optBoolean("own") })
        for ((button, size) in listOf("縮小" to "110", "拡大" to "125")) {
            change("put", "kind" to "settings", "id" to "", "key" to "TextZoom", "value" to "115")
            ui.onNodeWithTag("settings").performScrollToNode(hasTestTag(button))
            tap(button)
            until { setting("TextZoom").text("value") == size }
        }
        change("put", "kind" to "settings", "id" to "", "key" to "TextZoom", "value" to "126")
        ui.activityRule.scenario.recreate()
        ready()
        assertEquals("126", setting("TextZoom").text("value"))
        capture("zoom")
    }

    private fun open(section: String, tag: String) {
        on { settings(section) }
        await("settings")
        ui.onNodeWithTag("settings").performScrollToNode(hasTestTag(tag))
    }

    @Test fun aKeyThatIsNotSavedStaysWhileTheSettingsScroll() {
        open("AiModel", "service")
        tap("service")
        tap("service:openai")
        until { !shown("service:openai") }
        type("key", "h4q9xw")
        val list = ui.onNodeWithTag("settings")
        ui.runOnIdle { ui.activity.window.decorView.findFocus()?.clearFocus() }
        list.performScrollToNode(hasTestTag("plugins-reload"))
        until { !shown("key") }
        list.performScrollToNode(hasTestTag("key"))
        tap("key-save")
        until { shown("key-state") }
        assertEquals("h4q9xw", m.connections.read(m.profile)?.token)
        tap("key-delete")
        until { shown("key") }
    }

    @Test fun theFontsAreUsedInTheirOrder() {
        val stock = setting("Font").text("stock")
        val mono = setting("MonoFont").text("stock")
        open("Look", "font:Font")
        tap("font:Font")
        type("フォントを検索", mono)
        ui.onNodeWithTag("フォントを検索").performImeAction()
        tap("font:$mono")
        assertEquals(listOf(stock, mono), setting("Font").strings("fonts"))
        ui.onNodeWithTag("font-grip:1", useUnmergedTree = true).performTouchInput { swipeUp(centerY, centerY - 1.5f * height) }
        ready()
        assertEquals(listOf(mono, stock), setting("Font").strings("fonts"))
        ui.onNodeWithTag("font-row:0").assertTextContains(mono)
        assertEquals(Fonts.family(listOf(mono, stock)), Look.family)
        capture("fonts")
        tap("dialog-close")
        ui.onNodeWithTag("font:Font").assertTextContains("$mono, $stock")
        tap("font:Font")
        val down = ui.onNodeWithTag("font-row:0").fetchSemanticsNode().config[SemanticsActions.CustomActions].single { it.label == "下へ" }
        on { down.action() }
        assertEquals(listOf(stock, mono), setting("Font").strings("fonts"))
        tap("font-remove:1")
        assertFalse(setting("Font").optBoolean("changed"))
        assertEquals(Look.stock, Look.family)
    }

    @Test fun anAccessKeyKeepsItsNameHoursAndExpiry() {
        fun kept(kind: String) = ask(native("access", "command" to "list")).rows(kind)
        open("AccessKeys", "key-add")
        tap("key-add")
        type("key-name-input", "x4jm8w")
        ui.onNodeWithTag("key-name-input").performImeAction()
        tap("key-hours:weekdays")
        tap("key-from:all")
        tap("menu:10:00")
        tap("key-presets")
        tap("menu:7 日")
        capture("key")
        val key = kept("keys").single()
        assertEquals("x4jm8w", key.text("name"))
        assertEquals("weekdays", key.text("hours"))
        assertEquals(List(5) { listOf(600) } + List(2) { emptyList() }, key.grid("days").map { day -> day.map { it.optInt("from") } })
        assertEquals(LocalDate.now().plusDays(7).toString(), key.text("expires").take(10))
        tap("key-hours:per_day")
        tap("key-day:6")
        capture("key-days")
        assertEquals(6, kept("keys").single().grid("days").count { it.isNotEmpty() })
        tap("key-hours:always")
        ui.onNodeWithTag("key-state").assertTextEquals("有効")
        tap("key-back")
        ui.onNodeWithTag("key:${key.text("id")}").assertTextContains("x4jm8w")
        on { layers.clear() }
        val rules = kept("rules").map { it.text("id") }
        open("McpConnection", "keyless-add")
        tap("keyless-add")
        tap("key-read:true")
        val rule = kept("rules").single { it.text("id") !in rules }
        assertTrue(rule.optBoolean("read_only"))
        tap("keyless-back")
        tap("keyless:${rule.text("id")}")
        tap("keyless-remove")
        assertEquals(rules, kept("rules").map { it.text("id") })
    }

    @Test fun aConnectedCalendarGoesBackToItsWorkspace() {
        fun place(name: String, read: Boolean) = json("href" to "/$name/", "name" to name, "read" to read)
        fun calendars() = ask(native("caldav", "command" to "list")).rows("accounts").flatMap { it.rows("calendars") }.associateBy { it.text("name") }
        val found = json(
            "base" to "https://az5pk3.example/dav/", "user" to "h4n8wq", "addresses" to emptyList<String>(),
            "calendars" to listOf(place("c7ge82", false), place("k3vw9r", true)),
        )
        val account = ask(native("caldav", "command" to "add", "values" to json("found" to "$found", "chosen" to "[\"/c7ge82/\"]", "name" to "t8mz4q"))).text("added")
        val own = calendars().getValue("c7ge82").text("workspace")
        assertTrue(own.isNotEmpty())
        assertTrue(calendars().getValue("k3vw9r").isNull("workspace"))
        val id = calendars().getValue("c7ge82").text("id")
        on { refresh() }
        tap("メニュー")
        val mark = { told: String -> ui.onAllNodes(hasTestTag("space-sync:$own") and hasContentDescription(told, substring = true)).fetchSemanticsNodes().isNotEmpty() }
        until { mark("オンライン") }
        assertEquals(1, ui.onAllNodes(SemanticsMatcher("sync of a workspace") { it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith("space-sync:") == true }).fetchSemanticsNodes().size)
        capture("space-sync")
        open("Sync", "caldav")
        tap("caldav-on:$id")
        assertTrue(calendars().getValue("c7ge82").isNull("workspace"))
        assertFalse(shown("caldav-link:$id"))
        tap("caldav-on:$id")
        assertEquals(own, calendars().getValue("c7ge82").text("workspace"))
        capture("caldav")
        on { layers.clear() }
        until { mark("パスワードかトークンを入力し直してください") }
        capture("space-sync-fault")
        tap("space-sync:$own")
        until { mark("パスワードかトークンを入力し直してください") }
        fun heard(before: JSONObject, now: JSONObject) = on { accounts.hears(json(account to before), json(account to now)) }
        val healthy = json("syncing" to false)
        heard(healthy, healthy)
        heard(healthy, json("syncing" to true))
        assertTrue(mark("パスワードかトークンを入力し直してください"))
        heard(json("syncing" to true), healthy)
        until { mark("オンライン") }
        open("Sync", "caldav")
        tap("caldav-link:$id")
        tap("menu:新しいワークスペース")
        assertFalse(calendars().getValue("c7ge82").text("workspace") in setOf("", own))
        tap("caldav-remove:$account")
        tap("confirm")
        assertTrue(calendars().isEmpty())
    }

    @Test fun anArtifactKeepsItsTextAndIsShownAsAPage() {
        tap("メニュー")
        tap("アーティファクト")
        tap("add-artifact")
        tap("menu:Markdown")
        type("artifact-title", NAMELESS)
        type("artifact-body", "# $CAT")
        ui.activityRule.scenario.recreate()
        ready()
        tap("dialog-close")
        val id = ask(screen("artifacts")).rows("rows").single().text("id")
        capture("artifacts")
        tap("edit:$id")
        await("artifact-body")
        ui.onNodeWithTag("artifact-title").assertTextContains(NAMELESS)
        ui.onNodeWithTag("artifact-body").assertTextContains("# $CAT")
        capture("artifact-edit")
        tap("open-artifact")
        await("artifact-view")
        assertEquals(Place("artifact", id), m.window.place)
        val saved = ask(native("edit", "kind" to "artifact", "id" to id)).obj("values")
        assertEquals(NAMELESS, saved.text("title"))
        assertEquals("# $CAT", saved.text("body"))
        expectPage(CAT)
        capture("artifact")
        val shown = pages().first()
        for (value in listOf("light", "dark")) {
            change("theme", "value" to value)
            expectPage(CAT)
            expectTone(value == "dark")
            assertSame(shown, pages().first())
        }
        capture("artifact-dark")
    }

    private fun told(script: String): String {
        val said = AtomicReference<String?>()
        ui.runOnUiThread { pages().first().evaluateJavascript(script) { said.set(it) } }
        until { said.get() != null }
        return said.get()!!
    }

    @Test fun anArtifactAsksTheAppAndIsWrittenOnItsPage() {
        val id = ask(edit("new_artifact", "task" to null, "kind" to "markdown", "body" to CAT)).text("id")
        on { window.go(Place("artifact", id)) }
        expectPage(CAT)
        told("window.seen = ''; malakt.render('# q7xk2m').then((html) => { window.seen = html }); ''")
        until { "<h1>q7xk2m" in told("window.seen").replace("\\u003C", "<") }
        tap("edit-artifact")
        val text = "document.getElementById('page')?.contentDocument?.querySelector('[data-md]')"
        until { told("location.pathname") == "\"/.edit/\"" && told("!!$text?.closest('[contenteditable=true]')") == "true" }
        capture("artifact-direct")
        told("{ const at = $text; at.textContent = 't8mz4q'; at.dispatchEvent(new Event('input', { bubbles: true })) } ''")
        until { "t8mz4q" in m.drafts["direct:$id"] }
        on { window.go(Place()) }
        ui.activityRule.scenario.recreate()
        on { window.go(Place("artifact", id)) }
        expectPage(CAT)
        tap("edit-artifact")
        until { "t8mz4q" in told("$text?.textContent") }
        told("{ const at = $text; at.textContent = 'k92cvb'; at.dispatchEvent(new Event('input', { bubbles: true })) } ''")
        told("document.getElementById('save').click()")
        until { "k92cvb" in ask(native("edit", "kind" to "artifact", "id" to id)).obj("values").text("body") }
        expectPage("k92cvb")
        until { m.drafts["direct:$id"].isEmpty() }
    }

    @Test fun aPageSendsOnlyWhereItIsAllowed() {
        val id = ask(edit("new_artifact", "task" to null, "kind" to "markdown", "body" to CAT)).text("id")
        on { window.go(Place("artifact", id)) }
        await("artifact-page")
        val server = ServerSocket(0)
        val serving = Thread {
            server.accept().use { line ->
                val heard = line.getInputStream().bufferedReader()
                while (!heard.readLine().isNullOrEmpty()) Unit
                line.getOutputStream().write("HTTP/1.1 200 OK\r\ncontent-length: 6\r\nconnection: close\r\n\r\nt8mz4q".toByteArray())
            }
        }.apply { start() }
        val origin = "http://127.0.0.1:${server.localPort}"
        val answers = mutableListOf<String>()
        fun fetch(n: Int) = on {
            val text = json("id" to n, "name" to "fetch", "args" to json("url" to "$origin/w5hk8d")).toString()
            run { traffic(id).hear(text) { answers += it } }
        }
        fetch(1)
        await("net-ask")
        capture("net-ask")
        tap("net-ask-deny")
        until { answers.size == 1 }
        assertTrue("許可されていません" in answers.single())
        tap("open-net")
        assertEquals("拒否", m.traffic(id).log.single().text("state"))
        tap("net-state:$origin")
        until { m.traffic(id).hosts.single().optBoolean("allowed") }
        fetch(2)
        until { answers.size == 2 }
        serving.join()
        server.close()
        assertTrue("\"status\":200" in answers.last())
        val p12 = File(m.cache, "n4rj9w.p12")
        p12.writeBytes(runner.context.assets.open("legacy.p12").use { it.readBytes() })
        on { run { traffic(id).add(android.net.Uri.fromFile(p12), "w8dz3nq7") } }
        until { m.traffic(id).certs.size == 1 }
        val cert = m.traffic(id).certs.single().text("id")
        assertEquals("w8dz3nq7", m.connections.secret("cert.${m.profile}.$cert"))
        tap("net-cert:$origin")
        tap("menu:n4rj9w.p12")
        until { m.traffic(id).hosts.single().text("cert") == cert }
        tap("net-sent:1")
        capture("net")
        change("theme", "value" to "dark")
        capture("net-dark")
        tap("net-cert-remove:n4rj9w.p12")
        until { m.traffic(id).certs.isEmpty() && m.connections.secret("cert.${m.profile}.$cert") == null }
        tap("net-forget:$origin")
        until { m.traffic(id).hosts.isEmpty() }
    }

    protected open fun expectTone(dark: Boolean) = until {
        val page = ui.onNodeWithTag("artifact-view").fetchSemanticsNode().boundsInWindow
        screenshot().getColor(page.center.x.toInt(), page.bottom.toInt() - 40).luminance() < .5f == dark
    }

    protected open fun expectPage(text: String) {
        val found = AtomicInteger()
        var asked = false
        until {
            ui.runOnUiThread {
                val page = WindowInspector.getGlobalWindowViews().firstNotNullOfOrNull(::pageIn)
                if (!asked && page?.progress == 100) {
                    asked = true
                    page.setFindListener { _, count, complete ->
                        if (complete && count > 0) found.set(count) else asked = !complete
                    }
                    page.findAllAsync(text)
                }
            }
            found.get() > 0
        }
    }

    private fun pages() = WindowInspector.getGlobalWindowViews().mapNotNull(::pageIn)

    private fun pageIn(view: View): WebView? = when (view) {
        is WebView -> view
        is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { pageIn(view.getChildAt(it)) }
        else -> null
    }

    @Test fun aWebPageFollowsTheDeviceWhateverTheThemeIs() {
        lateinit var browsing: Browsing
        ui.runOnUiThread { browsing = Browsing(app) }
        for ((value, device) in listOf("light" to true, "dark" to false, "light" to false, "dark" to true)) {
            change("theme", "value" to value)
            ui.runOnUiThread { browsing.hold(ui.activity, device) }
            val dark = AtomicReference("")
            until {
                ui.runOnUiThread { browsing.web.evaluateJavascript("matchMedia('(prefers-color-scheme: dark)').matches", dark::set) }
                dark.get() == device.toString()
            }
        }
        ui.runOnUiThread { browsing.web.destroy() }
    }

    @Test fun aLockedProfileShowsNothingUntilItIsUnlocked() {
        write(CAT)
        on { window.go(Place("list", "all")) }
        type("quick-add", NAMELESS)
        on {
            authentication = mine to true
            verified(true)
        }
        assertTrue(m.lockEnabled)
        ui.onAllNodesWithText(CAT).onFirst().assertExists()
        on { lock() }
        ui.onNodeWithTag("unlock").assertIsDisplayed()
        ui.onNodeWithText(CAT).assertDoesNotExist()
        on {
            authentication = mine to null
            verified(false)
        }
        ui.onNodeWithTag("unlock").assertIsDisplayed()
        on {
            authentication = mine to null
            verified(true)
        }
        ui.onAllNodesWithText(CAT).onFirst().assertExists()
        ui.onNodeWithTag("quick-add").assertTextContains(NAMELESS)
        on { settings("Security") }
        tap("lock-now")
        ui.onNodeWithTag("unlock").assertIsDisplayed()
        on {
            authentication = mine to false
            verified(true)
        }
        assertFalse(m.lockEnabled)
        ui.onNodeWithTag("unlock").assertDoesNotExist()
    }

    @Test fun theLockWaitsForItsMinutesAndOpensForTheOwnerByItself() {
        write(CAT)
        var now = 0L
        on {
            clock = { now }
            authentication = mine to true
            verified(true)
        }
        change("put", "kind" to "settings", "id" to "", "key" to "AutoLock", "value" to "5")
        on { refresh() }
        until { m.base.text("autoLock") == "5" }
        on {
            resetTimer()
            background()
        }
        now = 299_000
        on { resumed() }
        assertFalse(m.locked)
        on { background() }
        now = 300_000
        on { resumed() }
        assertTrue(m.locked)
        until { asked == 1 }
        on { verified(false) }
        ui.onNodeWithTag("unlock").assertIsDisplayed()
        assertEquals(1, asked)
        on { background() }
        until { asked == 2 }
        on { resumed() }
        on { verified(true) }
        ui.onNodeWithTag("unlock").assertDoesNotExist()
        on { lock() }
        ui.onNodeWithTag("unlock").assertIsDisplayed()
        assertEquals(2, asked)
        unlock()
    }

    @Test fun theLockForgetsWhatWasReadAndTheUnlockReadsItAgain() {
        val task = write(CAT)
        on {
            window.go(Place("bot", base.text("mainBotId")))
            window.task = task
        }
        assertTrue(m.shell.length() > 0 && m.base.length() > 0)
        locks(true)
        on { lock() }
        assertEquals(0, m.shell.length() + m.minds.size)
        assertFalse(m.base.has("mainBot") || m.base.obj("jobs").has("waiting"))
        unlock()
        until { m.shell.length() > 0 && m.base.has("mainBot") }
        assertEquals(task, m.window.task)
        assertEquals(CAT, ask(screen("task", "id" to task)).text("title"))
        assertEquals(false, ask(edit("undo")).optBoolean("undone"))
    }

    @Test fun aBotAtWorkGoesOnWithItsToolsBehindTheLock() {
        ready()
        change("put", "kind" to "settings", "id" to "", "key" to "AiAutoRun", "value" to "true")
        on { refresh() }
        until { m.base.obj("jobs").optBoolean("auto") }
        stage("hold")
        answering("offer")
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        val talk = m.talk(bot)
        until { talk.form != null }
        type("message", "見当がつかぬ")
        tap("送信")
        until { talk.running }
        locks(true)
        on { lock() }
        assertTrue(m.base.obj("jobs").optBoolean("auto") && m.base.rows("services").isNotEmpty())
        stage("go")
        until { !talk.running && talk.history.map { it.text("kind") } == listOf("time", "me", "tools", "bot", "choices") }
        assertEquals("", talk.fault)
        assertTrue(m.locked)
        unlock()
    }

    @Test fun aWorkspaceDeletedBehindTheLockIsLeftAfterTheUnlock() {
        val space = change("new_workspace").text("id")
        on { refresh() }
        until { m.shell.rows("workspaces").any { it.text("id") == space } }
        on {
            window.go(Place("list", space))
            window.go(Place("timer"))
        }
        locks(true)
        on { lock() }
        change("delete_workspace", "id" to space)
        unlock()
        until { m.shell.length() > 0 }
        until { m.window.back.none { it.id == space } }
        assertEquals(Place("timer"), m.window.place)
    }

    @Test fun oneUnlockOpensEveryProfile() {
        on { addProfile() }
        val other = m.profile
        locks(true)
        on { selectProfile(mine) }
        until { m.profile == mine }
        locks(true)
        on { selectProfile(other) }
        until { m.profile == other }
        assertTrue(m.lockEnabled && !m.locked)
        assertEquals(0, asked)
        on { lock() }
        on { selectProfile(mine) }
        until { m.profile == mine && asked == 1 }
        assertTrue(m.locked)
        on { verified(true) }
        assertFalse(m.locked)
        on { selectProfile(other) }
        until { m.profile == other }
        assertFalse(m.locked)
        assertEquals(1, asked)
    }

    @Test fun aDraftStaysInTheProfileItWasWrittenIn() {
        val left = "direct:w6jt3p"
        val other = "direct:k92cvb"
        on { drafts[other] = NAMELESS }
        on { addProfile() }
        on { keepDraft(mine, left, CAT) }
        assertEquals("", m.drafts[left])
        on { selectProfile(mine) }
        until { m.profile == mine && m.drafts[left] == CAT }
        assertEquals(NAMELESS, m.drafts[other])
    }

    @Test fun aNewNoticeRingsOnTheDeviceAndOpensItsTask() {
        val manager = app.getSystemService(NotificationManager::class.java)
        runner.uiAutomation.grantRuntimePermission(app.packageName, Manifest.permission.POST_NOTIFICATIONS)
        on { schedule(true) }
        val task = write(CAT)
        val person = change("new_person", "id" to task).text("id")
        val ticket = ask(edit("issue_ticket", "id" to task, "person" to person)).text("secret")
        ask(native("console", "line" to "redeem $ticket --message $NAMELESS"))
        on { renew() }
        val lead = "$mine."
        val told = { manager.activeNotifications.filter { it.tag.orEmpty().startsWith(lead) } }
        until { told().size == 1 }
        assertTrue(CAT in told().single().notification.extras.getString(Notification.EXTRA_TITLE).orEmpty())
        val id = told().single().tag.removePrefix(lead)
        val pressed = Intent().setData(Uri.parse("malakt://notice/$mine/$id"))
        val (profile, notice) = Alerts.told(pressed)!!
        locks(true)
        on { lock() }
        on { opens(profile, notice) }
        assertEquals("", m.window.task)
        unlock()
        until { m.window.task == task && m.shell.optInt("unread") == 0 }
        manager.cancelAll()
    }

    @Test fun dueTasksHaveAlarmsWhileTheyAreOn() {
        val alarms = app.getSharedPreferences("alerts", 0)
        val task = write(CAT)
        change("date", "id" to task, "field" to "due", "value" to "${LocalDate.now().plusDays(3)} 13:25")
        on { schedule(true) }
        assertTrue(alarms.getStringSet(mine, emptySet())!!.single().startsWith("$mine.$task"))
        val at = JSONObject(alarms.getString("times.$mine", "{}")!!).let { it.getLong(it.keys().next()) }
        assertEquals(LocalDate.now().plusDays(3).atTime(13, 25).atZone(ZoneId.systemDefault()).toEpochSecond(), at)
        on { schedule(false) }
        assertTrue(alarms.getStringSet(mine, emptySet())!!.isEmpty())
    }

    @Test fun theHttpServerAnswersWithItsKeyAndStops() {
        write(CAT)
        val made = ask(native("access", "command" to "issue"))
        ask(native("access", "command" to "read_only", "id" to made.text("made"), "values" to json("value" to "true")))
        val key = made.text("secret")
        on { settings("McpConnection") }
        tap("http-start")
        await("http-stop")
        val url = URI(ask(native("mcp", "command" to "status")).text("url"))
        val reply = post(url, key)
        assertTrue(reply, CAT in reply)
        assertFalse(CAT in post(url, "p4wz8c"))
        capture("http")
        tap("http-stop")
        await("http-start")
        assertTrue(runCatching { post(url, key) }.isFailure)
    }

    @Test fun aLockedScreenAnswersOnlyTheKeysAllowedWhileLocked() {
        write(CAT)
        val (shut, open) = List(2) { ask(native("access", "command" to "issue")) }
        ask(native("access", "command" to "while_locked", "id" to open.text("made"), "values" to json("value" to "true")))
        on { settings("McpConnection") }
        tap("http-start")
        await("http-stop")
        val url = URI(ask(native("mcp", "command" to "status")).text("url"))
        assertTrue(CAT in post(url, shut.text("secret")))
        on { lock() }
        assertFalse(CAT in post(url, shut.text("secret")))
        assertTrue(CAT in post(url, open.text("secret")))
        on {
            authentication = mine to null
            verified(true)
        }
        assertTrue(CAT in post(url, shut.text("secret")))
        Main.stopHttp()
    }

    private fun post(url: URI, key: String): String = Socket(url.host, url.port).use { socket ->
        val body = json("jsonrpc" to "2.0", "id" to 1, "method" to "tools/call", "params" to json("name" to "list_tasks", "arguments" to JSONObject())).toString()
        val head = listOf(
            "POST ${url.path} HTTP/1.1", "Host: ${url.host}:${url.port}", "Authorization: Bearer $key", "Content-Type: application/json",
            "Accept: application/json, text/event-stream", "Content-Length: ${body.length}", "Connection: close",
        )
        socket.soTimeout = 10_000
        socket.outputStream.write((head.joinToString("\r\n") + "\r\n\r\n" + body).toByteArray())
        socket.outputStream.flush()
        socket.inputStream.bufferedReader().readText()
    }

    @Test fun backgroundsReachTheBottomOfTheScreen() {
        for ((place, tag) in listOf(
            Place("bot", m.base.text("mainBotId")) to "bot-page", Place("terminal") to "terminal-page", Place("timer") to "timer-page",
            Place("pomodoro") to "pomodoro-page",
        )) {
            on { window.go(place) }
            reachesTheEdge(tag)
        }
    }

    @Test fun aClockWearsTheChosenBackgroundColorAndFont() {
        change("theme", "value" to "light")
        on { window.go(Place("timer")) }
        for ((menu, name) in listOf("背景" to "朝もや", "配色" to "木苺", "フォント" to "明朝", "終了音" to "銅鑼")) {
            await("表示テーマ")
            tap("表示テーマ")
            tap("menu:$menu")
            tap("menu:$name")
            ready()
        }
        val style = ask(native("clock")).obj("style")
        assertEquals("scene", style.text("back"))
        assertEquals("#da4775", style.text("accent"))
        assertEquals("serif", style.text("font"))
        capture("clock-dressed")
        for (face in listOf("flip", "kanji", "jacket")) {
            ask(native("clock", "command" to "face", "task" to face))
            on { window.go(Place("home")) }
            on { window.go(Place("timer")) }
            capture("clock-$face")
        }
        change("theme", "value" to "dark")
        capture("clock-dark")
        tap("表示テーマ")
        tap("menu:装飾を標準に戻す")
        until { ask(native("clock")).obj("style").text("back").isEmpty() }
    }

    @Test fun clocksThatEndTogetherSoundTogether() {
        val owners = listOf("timer", "pomodoro")
        for (owner in owners) ask(edit("clock_style", "owner" to owner, "set" to json("sound" to "plugin:studio/bell")))
        ui.runOnUiThread { for (owner in owners) Chime.ring(m, json("owner" to owner, "field" to "sound")) }
        until { owners.all { Chime.players[it]?.isPlaying == true } }
    }

    @Test fun aTimerThatEndsOnAnotherPageLeavesItsNotice() {
        on { window.go(Place("timer")) }
        ask(native("clock", "command" to "duration", "task" to "0:02"))
        ask(native("clock", "command" to "start"))
        on { window.go(Place("home")) }
        on { run { load() } }
        until { ask(screen("notices")).rows("rows").any { it.text("text").contains("タイマー") } }
    }

    @Test fun everyPlaceAndDialogOpens() {
        val task = write(CAT)
        write(NAMELESS)
        change("status", "id" to task, "status" to "in_process")
        change("comment", "id" to task, "body" to NAMELESS)
        for (value in listOf("light", "dark")) {
            change("theme", "value" to value)
            val mark = if (value == "dark") "dark-" else ""
            for (kind in listOf("home", "browser", "timer", "pomodoro")) {
                on { window.go(Place(kind)) }
                capture(mark + kind)
            }
            on { window.go(Place("list", "all")) }
            capture("${mark}tasks")
            on { window.task = task }
            capture("${mark}detail")
            for ((name, open) in listOf<Pair<String, Mobile.() -> Unit>>(
                "notices" to { notices() }, "stats" to { stats("all") }, "history" to { history(task) }, "profiles" to { profileMenu(Rect(500f, 40f, 700f, 90f)) },
            )) {
                on(open)
                capture(mark + name)
                on { layers.clear() }
            }
        }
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

    private fun answers(within: String, deep: Int, leaving: Set<String>, open: () -> Unit) {
        val silent = mutableListOf<String>()
        val known = mutableSetOf<String>()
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
            for (one in here) {
                if (!enter(path)) continue
                if (ui.onAllNodes(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true) and SemanticsMatcher("answers as $one") { handle(it) == one }, true).fetchSemanticsNodes().isNotEmpty() && here.size > 1) continue
                val before = sight()
                val kept = stored()
                val layers = m.layers.stack.size
                val under = handles("").toSet()
                if (!press(one)) continue
                if (runCatching { ui.waitUntil(5_000) { ui.waitForIdle(); sight() != before || stored() != kept } }.isFailure) silent += (path + one).joinToString(" > ")
                else if (one !in OTHERS && path.size + 1 < deep && m.layers.stack.size > layers) look(path + one, under)
            }
        }
        gated { look(emptyList(), emptySet()) }
        val writes = roots().flatMap(::everyNode).any { it.config.getOrNull(SemanticsProperties.TestTag) == within && everyNode(it).any { one -> SemanticsActions.SetText in one.config || SemanticsActions.SetProgress in one.config } }
        assertTrue("$within has nothing to press", known.isNotEmpty() || writes)
        assertEquals("$within ${known.size}", emptyList<String>(), silent)
    }

    private fun settingsAnswer(page: String, before: () -> Unit = {}, asks: (String) -> Boolean = { true }) = gated {
        val faults = mutableListOf<String>()
        for (section in ask(screen("settings", "q" to "")).rows("pages").first { it.text("id") == page }.rows("sections").filter { asks(it.text("id")) }) {
            val rows = section.rows("rows")
            val open = {
                on { settings(section.text("id")) }
                until { rows.any { shown("setting:${it.text("id")}") } }
            }
            on { layers.clear() }
            open()
            for (row in rows) {
                val id = row.text("id")
                if (!shown("setting:$id")) {
                    before()
                    runCatching { ui.waitUntil(5_000) { ui.waitForIdle(); shown("setting:$id") } }
                }
                if (!shown("setting:$id")) {
                    if (id !in SOMETIMES && row.text("look") !in SOMETIMES) faults += "$id is missing"
                    continue
                }
                runCatching { answers("setting:$id", 3, LEAVING, open) }.onFailure { faults += "$id: ${it.message}" }
                on { layers.clear() }
                open()
            }
        }
        assertEquals(emptyList<String>(), faults)
    }

    @Test fun everyControlOfTheThemesAnswers() = settingsAnswer("Appearance") { it in setOf("Theme", "Layout", "Backdrop") }

    @Test fun everyControlOfTheLookAnswers() = settingsAnswer("Appearance") { it == "Look" }

    @Test fun everyControlOfTheDisplayAndTheAppAnswers() =
        settingsAnswer("Appearance", { change("put", "kind" to "settings", "id" to "", "key" to "AppNameShown", "value" to true) }) { it in setOf("Display", "App") }

    @Test fun everyControlOfTheGeneralSettingsAnswers() = settingsAnswer("General")

    @Test fun everyControlOfTheTaskSettingsAnswers() = settingsAnswer("Tasks")

    @Test fun everyControlOfTheWorkspaceSettingsAnswers() = settingsAnswer("Workspaces")

    @Test fun everyControlOfTheAiSettingsAnswers() {
        on { connections.write("option.local.$mine", Connection("https://r5mt28.example/changing", "xn3v7k", provider = "local")) }
        settingsAnswer("Ai")
    }

    @Test fun everyControlOfTheNoticeSettingsAnswers() {
        settingsAnswer("Notices", { change("put", "kind" to "settings", "id" to "", "key" to "DoneOn", "value" to true) })
    }

    @Test fun everyControlOfThePeopleAnswers() = settingsAnswer("People")

    @Test fun everyControlOfTheConnectionsAnswers() = withCalendar { settingsAnswer("Sync") }

    @Test fun everyControlOfTheSecurityAnswers() = settingsAnswer("Security")

    @Test fun everyControlOfTheKeysAndPluginsAnswers() {
        settingsAnswer("Keys")
        settingsAnswer("Plugins")
    }

    @Test fun everyControlOfTheHomeAnswers() {
        write(CAT)
        answers("", 3, LEAVING) { on { window.menu = false; window.task = ""; window.go(Place()) } }
    }

    @Test fun everyControlOfTheMenuAnswers() {
        write(CAT)
        answers("", 3, LEAVING) { on { window.task = ""; window.go(Place()); window.menu = true } }
    }

    @Test fun everyControlOfAListAnswers() {
        answers("", 3, LEAVING) {
            on { window.menu = false; window.task = ""; window.go(Place("list", "all")) }
            if (m.shell.rows("workspaces").isEmpty() || ask(screen("list", "scope" to "all", "tab" to "open", "q" to "")).rows("rows").isEmpty()) write(CAT)
        }
    }

    @Test fun everyControlOfATaskAnswers() {
        answers("", 3, LEAVING) {
            val id = write(CAT)
            change("comment", "id" to id, "body" to NAMELESS)
            on { window.menu = false; window.go(Place("list", "all")); window.task = id }
        }
    }

    @Test fun everyControlOfAChatAnswers() {
        answers("", 3, LEAVING + "新しいチャット") { on { window.menu = false; window.task = ""; window.go(Place("bot", base.text("mainBotId"))) } }
    }

    @Test fun everyControlOfTheClocksAndTheBrowserAnswers() {
        for (kind in listOf("timer", "pomodoro", "browser", "terminal")) answers("", 3, LEAVING) { on { window.menu = false; window.task = ""; window.go(Place(kind)) } }
    }

    @Test fun everyControlOfAnArtifactAnswers() {
        answers("", 3, LEAVING) {
            val id = ask(edit("new_artifact", "task" to null, "kind" to "markdown", "body" to CAT)).text("id")
            on { window.menu = false; window.task = ""; window.go(Place("artifact", id)) }
            await("edit-artifact")
        }
    }

    @Test fun aShellCommandRunsAfterItIsApproved() {
        on { window.go(Place("terminal")) }
        type("terminal-input", "sh printf 'q2sg9v' | tr a-z A-Z")
        tap("terminal-run")
        tap("confirm")
        until { !m.window.terminal.console.busy }
        assertTrue("Q2SG9V" in m.window.terminal.console.output)
        capture("shell")
        assertEquals("X84JMW", ask(native("shell", "line" to "printf x84jmw | tr a-z A-Z")).text("output"))
    }

    private fun stage(what: String) = ask(link("stage", "do" to what))

    private fun locks(on: Boolean) = ui.runOnUiThread {
        m.authentication = m.profile to on
        m.verified(true)
    }

    private fun unlock() {
        ui.runOnUiThread {
            m.authentication = m.profile to null
            m.verified(true)
        }
        ready()
    }

    private fun join() {
        val code = stage("code").text("typed")
        type("pc-code", code.replace(" ", "").lowercase())
        await("pc-joining")
        await("pc-name")
    }

    private fun joinPc() {
        runner.uiAutomation.grantRuntimePermission(app.packageName, Manifest.permission.CAMERA)
        tap("プロファイル")
        capture("profile")
        tap("profile-sync")
        await("needs-lock")
        assertFalse(shown("scanner"))
        capture("pc-needs-lock")
        locks(true)
        await("scanner")
        type("pc-code", "k7o2m")
        until { ui.onNodeWithTag("pc-code").fetchSemanticsNode().config[SemanticsProperties.EditableText].text == "K702 M" }
        capture("pc-code")
        join()
        capture("pc-joining")
        tap("pc-stop")
        await("pc-code")
        stage("knock")
        tap("pc-no")
        await("pc-code")
        stage("knock")
        await("pc-yes")
        capture("pc-asked")
        tap("pc-yes")
        until { m.mirrored && !m.locked && m.edits && m.stamp > 0 }
        ready()
        on { layers.clear() }
    }

    private fun addPc() {
        joinPc()
        on { selectProfile(mine) }
        until { m.profile == mine && !m.locked }
        ready()
        open("Remote", "pcs")
        await("pc-state")
        until { ui.onAllNodesWithTag("pc-state", true).fetchSemanticsNodes().any { "接続中" in it.config[SemanticsProperties.Text].joinToString() } }
        assertEquals(listOf("t4hz9wqm"), m.remote.pcs.map { it.text("name") })
        assertFalse(prefs.all.values.any { m.connections.linkKey in it.toString() })
        on { layers.hush() }
    }

    @Test fun theModelOfThePcIsShownAndChosenOnThePhone() {
        joinPc()
        val bot = m.base.text("mainBotId")
        on { openChat(bot) }
        until { ui.onAllNodesWithText("n3v8qd").fetchSemanticsNodes().isNotEmpty() }
        capture("mirror-bot")
        tap("model")
        tap("model:w5t2kr")
        until { ui.onAllNodesWithText("w5t2kr").fetchSemanticsNodes().isNotEmpty() }
        on { settings("AiModel") }
        await("service")
        await("model")
        tap("effort:high")
        until { minds() == "high" }
        tap("fast:on")
        until { knob("fast") == "on" }
        capture("mirror-ai")
        assertTrue(ui.onAllNodesWithTag("setting:AiServer").fetchSemanticsNodes().isEmpty())
        val before = m.stamp
        tap("service")
        tap("service:local")
        until { m.minds[m.mindKey()]?.said?.obj("service")?.text("id") == "local" }
        await("text:AiServer")
        await("key-state")
        assertTrue(ui.onAllNodesWithTag("setting:AiEffort").fetchSemanticsNodes().isEmpty())
        assertEquals(before, m.stamp)
        capture("mirror-local")
        tap("server:http://w8r3kd.example:11434")
        until { m.minds[m.mindKey()]?.said?.obj("rows")?.obj("AiServer")?.text("value") == "http://w8r3kd.example:11434" }
        tap("server-search")
        tap("service")
        tap("service:claude")
        until { ui.onAllNodesWithTag("setting:AiServer").fetchSemanticsNodes().isEmpty() }
        await("setting:AiEffort")
        on { layers.clear() }
        on { openChat(base.text("mainBotId")) }
        await("effort")
        ui.onNodeWithTag("effort").assertContentDescriptionEquals("モデルの設定: high · Fast")
        tap("effort")
        capture("model-settings")
        tap("menu:1M")
        tuned("high · 1M · Fast")
        tap("effort")
        tap("menu:Fast")
        tuned("high · 1M")
        on { act("theme", "value" to "dark") }
        tap("effort")
        capture("model-settings-dark")
        on { layers.clear() }
    }

    @Test fun theDepthsOfALocalModelAreOnlyTheOnesItHas() {
        val (local, api) = listOf("local", "custom").map { id -> services().first { it.text("id") == id } }
        assertEquals(emptyList<Pair<String, String>>(), m.levels(local, Connection.make(local), "q7xk2mvp"))
        assertEquals(listOf("default", "low", "medium", "high", "xhigh", "max"), m.levels(api, Connection.make(api), "q7xk2mvp").map { it.first })
    }

    private fun state(told: String) =
        ui.onAllNodes(hasTestTag("sync-now") and hasContentDescription(told, substring = true)).fetchSemanticsNodes().isNotEmpty()

    private fun tuned(told: String) = until { ui.onAllNodes(hasTestTag("effort") and hasContentDescription("モデルの設定: $told")).fetchSemanticsNodes().isNotEmpty() }

    private fun knob(id: String) = m.minds[m.mindKey()]?.said?.rows("controls")?.firstOrNull { it.text("id") == id }?.text("value")

    private fun minds() = m.minds[m.mindKey()]?.said?.text("effort")

    @Test fun theUsageAndTheContextStandInTheChat() {
        val bot = ask(screen("base")).text("mainBotId")
        answering("still")
        on { openChat(bot) }
        say(bot, CAT)
        await("usage")
        ui.onNodeWithTag("usage").assertContentDescriptionContains("コンテキスト", substring = true)
        tap("usage")
        ui.onNodeWithText("ツール定義", useUnmergedTree = true).assertIsDisplayed()
        capture("usage-context")
        on { layers.clear() }
        joinPc()
        on { openChat(base.text("mainBotId")) }
        await("usage")
        ui.onNodeWithTag("usage").assertContentDescriptionEquals("使用量 残り 16%")
        capture("usage-chat")
        tap("usage")
        for (told in listOf("5 時間", "残り 88%", "40K / 200K 20%", "会話", "w8dk3r")) ui.onNodeWithText(told, useUnmergedTree = true).assertExists()
        ui.onNodeWithTag("usage-page").assertExists()
        capture("usage-plan")
        on { act("theme", "value" to "dark") }
        capture("usage-plan-dark")
        on { layers.clear() }
    }

    @Test fun everythingAChatOfThePcHoldsIsShownAndCanBeOpened() {
        joinPc()
        val chat = stage("turns").text("chat")
        val bot = m.base.text("mainBotId")
        until { ask(screen("chats", "q" to "")).rows("rows").any { it.text("id") == chat } }
        on { openChat(bot, chat) }
        await("choices")
        capture("turns-end")
        val seen = { tag: String -> ui.onNodeWithTag("history").performScrollToNode(hasTestTag(tag)) }
        seen("refs")
        until { ui.onAllNodesWithTag("file:h7wq3z.bmp", true).fetchSemanticsNodes().any { it.size.width == it.size.height } }
        capture("turns")
        val chooser = InstrumentationRegistry.getInstrumentation().addMonitor(IntentFilter(Intent.ACTION_CHOOSER), null, true)
        hold("file:h7wq3z.bmp")
        capture("picture-menu")
        tap("menu:ほかのアプリで開く")
        until { chooser.hits == 1 }
        InstrumentationRegistry.getInstrumentation().removeMonitor(chooser)
        ui.onNodeWithText("（編集済み）", useUnmergedTree = true).assertExists()
        tap("ref:k92cvb")
        until { m.talk(bot).fault == "タスク「k92cvb」は削除されています" }
        on { talk(bot).fault = "" }
        tap("file:b8nq3v.txt")
        until { "b8nq3v.txt" in m.layers.notice?.text.orEmpty() }
        seen("agents")
        ui.onNodeWithText("y9fz3w", useUnmergedTree = true).assertExists()
        on { act("theme", "value" to "dark") }
        capture("turns-dark")
        seen("replied")
        tap("open:Claude Code の返事")
        ui.onAllNodesWithText("どこで生れたか").onLast().assertExists()
        capture("turns-talk")
        on { layers.clear() }
        tap("continue-run")
        until { m.window.place.kind == "terminal" && (m.window.terminal.pane as? Far)?.terminal != null }
        on { openChat(bot, chat) }
        await("history")
        seen("refs")
        tap("ref:q7xk2m")
        until { m.window.task.isNotEmpty() }
    }

    @Test fun aProfileOfThePcOpensOnThePhone() {
        write("k92cvb")
        joinPc()
        val key = m.profile
        until { m.profiles.text(key) == "g6r1nxkd" }
        until { Look.scene == "sky" }
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        ui.onNodeWithText("k92cvb").assertDoesNotExist()
        val before = System.currentTimeMillis()
        await("fab")
        val list = ui.onNode(hasScrollToNodeAction() and hasAnyAncestor(hasTestTag("list")))
        list.performScrollToNode(hasTestTag("quick-add"))
        type("quick-add", "w8dk3r")
        tap("quick-submit")
        until { "w8dk3r" in ask(screen("list", "scope" to "all")).toString() }
        until { runCatching { list.performScrollToNode(hasText("w8dk3r")) }.isSuccess }
        ui.onNodeWithText("w8dk3r").assertIsDisplayed()
        list.performScrollToNode(hasText(CAT))
        until { state("オンライン") }
        capture("mirror")
        tap("sync-now")
        until { state("更新中") }
        capture("mirror-updating")
        until { state("同期完了") }
        capture("mirror-synced")
        until { state("オンライン") }
        tap("プロファイル")
        until { ui.onAllNodesWithText("最終同期", substring = true, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
        capture("mirror-profiles")
        on { layers.clear() }
        val rows = { shown: JSONObject -> shown.rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }.map { it.text("id") } }
        val pages = rows(ask(screen("settings", "q" to "")))
        assertTrue(pages.containsAll(listOf("TaskStatus", "WorkspaceSettings", "AiBots", "AiAutoRun", "AiRoutines", "AlertTimed", "People", "McpKeys", "LockOn")))
        on { settings("AiBots", base.text("mainBotId")) }
        await("setting:AiBots")
        await("bot-name-input")
        capture("mirror-bot-settings")
        on { layers.clear() }
        val live = { id: String -> ask(screen("settings", "q" to "")).rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }.first { it.text("id") == id } }
        on { settings("AiModel") }
        type("key", "h4q9xw")
        tap("key-save")
        until { live("AiKey").text("text") == "••••" }
        capture("mirror-key")
        tap("key-delete")
        until { live("AiKey").text("text").isEmpty() }
        type("custom-name", "d6m2zt")
        reach("custom-name").performImeAction()
        until { live("AiCustom").text("name") == "d6m2zt" }
        capture("mirror-services")
        on { layers.clear() }
        on { settings("AiGithub") }
        tap("github-read")
        ui.onNodeWithText("@w8r3kd").assertIsDisplayed()
        capture("mirror-github")
        on { layers.clear() }
        on { settings("McpConnection") }
        await("setting:McpHttp")
        capture("mirror-http")
        on { layers.clear() }
        on { settings("Sync") }
        await("setting:CalDav")
        capture("mirror-caldav")
        on { layers.clear() }
        on { settings("Pc") }
        await("setting:PcDownload0")
        tap("switch:PcDownload1")
        until { live("PcDownload1").text("value") == "true" }
        await("wipe:PcBrowserData")
        capture("mirror-pc")
        on { layers.clear() }
        on { settings("Plugins") }
        tap("plugin-switch:k92cvb")
        tap("plugin-approve")
        await("plugin-folders")
        ui.onNodeWithTag("plugin-folder-remove:/n4rj9w/t8mz4q").assertExists()
        capture("mirror-plugins")
        on { layers.clear() }
        until { ask(native("plugin", "command" to "list")).rows("packages").first().optBoolean("enabled") }
        stage("view")
        until { state("閲覧のみ") }
        until { !shown("fab") && !shown("quick-add") }
        capture("mirror-view")
        on { openChat(base.text("mainBotId")) }
        until { !shown("message") }
        on { window.go(Place("list", "all")) }
        stage("edit")
        until { shown("fab") && !state("閲覧のみ") }
        until { ask(far("info")).optLong("at") > before }
        stage("off")
        until { state("オフライン") }
        until { !m.edits && !shown("fab") }
        assertTrue("w8dk3r" in ask(screen("list", "scope" to "all")).toString())
        ui.onAllNodesWithText(CAT).onFirst().assertIsDisplayed()
        assertTrue(state("最終同期"))
        capture("mirror-away")
        on { openChat(base.text("mainBotId")) }
        type("message", CAT)
        capture("mirror-away-bot")
        tap("送信")
        await("message")
        assertEquals(CAT, ui.onNodeWithTag("message").fetchSemanticsNode().config[SemanticsProperties.EditableText].text)
        assertFalse(shown("fault"))
        assertTrue(m.nudges > 0)
        val nudges = m.nudges
        on { act("theme", "value" to "dark") }
        until { m.nudges > nudges }
        assertTrue(m.layers.notice?.danger != true)
        capture("mirror-away-told")
        on { window.go(Place("list", "all")) }
        stage("on")
        until { m.edits && shown("fab") && !state("オフライン") }
        stage("bare")
        await("pc-needs-lock")
        ui.onNodeWithText(CAT).assertDoesNotExist()
        assertThrows(IllegalStateException::class.java) { ask(screen("list", "scope" to "all")) }
        capture("mirror-pc-needs-lock")
        on { selectProfile("data") }
        until { m.profile == "data" && Look.scene.isEmpty() }
        on { selectProfile(key) }
        until { m.profile == key && !m.locked && shown("pc-needs-lock") && Look.scene == "sky" }
        ui.onNodeWithText(CAT).assertDoesNotExist()
        stage("on")
        until { m.edits && !shown("pc-needs-lock") }
        on { window.go(Place("list", "all")) }
        await("fab")
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        on { syncSheet(key) }
        until { ui.onAllNodesWithTag("mirror-pc").fetchSemanticsNodes().isNotEmpty() && ui.onNodeWithTag("mirror-name").fetchSemanticsNode().config[SemanticsProperties.EditableText].text == "g6r1nxkd" }
        tap("mirror-sync")
        until { SemanticsProperties.Disabled !in ui.onNodeWithTag("mirror-name").fetchSemanticsNode().config }
        type("mirror-name", "z6qp3n")
        ui.onNodeWithTag("mirror-name").performImeAction()
        until { m.profiles.text(key) == "z6qp3n" && shown("mirror-saved") }
        assertFalse(ui.onNodeWithTag("mirror-name").fetchSemanticsNode().config[SemanticsProperties.Focused])
        capture("mirror-name")
        until { !shown("mirror-saved") }
        tap("mirror-sync")
        until { m.profiles.text(key) == "g6r1nxkd" }
        on { layers.clear() }
        ui.runOnUiThread { m.lock() }
        await("unlock")
        ui.onNodeWithText(CAT).assertDoesNotExist()
        unlock()
        until { m.edits && shown("fab") }
        locks(false)
        await("needs-lock")
        ui.onNodeWithText(CAT).assertDoesNotExist()
        assertThrows(IllegalStateException::class.java) { ask(screen("list", "scope" to "all")) }
        capture("mirror-needs-lock")
        locks(true)
        until { !m.locked && m.edits && shown("fab") }
        on { syncSheet(key) }
        tap("mirror-drop")
        tap("confirm")
        until { !m.profiles.has(key) }
        assertEquals("data", m.profile)
        assertFalse(File(app.filesDir, "$key.sqlite3").exists())
    }

    private fun screenOfPc(): View {
        fun find(view: View): View? = if (view.onCheckIsTextEditor() && view.javaClass.name.endsWith("GridView")) view
        else (view as? ViewGroup)?.let { group -> (0 until group.childCount).firstNotNullOfOrNull { find(group.getChildAt(it)) } }
        return WindowInspector.getGlobalWindowViews().firstNotNullOf(::find)
    }

    private fun pictureOfPc(): Bitmap {
        ui.waitForIdle()
        val at = ui.onNodeWithTag("pc-screen").fetchSemanticsNode().boundsInRoot
        return Bitmap.createBitmap(screenshot(), at.left.toInt(), at.top.toInt(), at.width.toInt(), at.height.toInt())
    }

    @Test fun aPcIsAddedAndItsTerminalIsUsed() {
        addPc()
        tap("pc-menu")
        tap("menu:名前を変更")
        name("m2c7yd8r")
        until { m.remote.pcs.single().text("name") == "m2c7yd8r" }
        capture("settings-pcs")
        on {
            layers.clear()
            window.go(Place("terminal"))
        }
        tap("pane-add")
        await("pc-new")
        capture("pc-places")
        tap("pc-new")
        val pane = m.window.terminal.pane as Far
        until { "$" in pane.sheet.text() }
        ui.onNodeWithTag("pc-screen").performTouchInput { click() }
        ui.runOnUiThread {
            val view = screenOfPc()
            val typing = checkNotNull(view.onCreateInputConnection(EditorInfo()))
            typing.setComposingText("吾輩は", 1)
            typing.commitText("吾輩は", 1)
            typing.commitText("猫で", 1)
            typing.deleteSurroundingText(1, 0)
            view.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER))
        }
        until { "> 吾輩は猫" in pane.sheet.text().lines() }
        assertNull(m.layers.notice)
        capture("pc-terminal")
        val tabs = ui.onNodeWithTag("pane-add").fetchSemanticsNode().boundsInRoot
        assertNotEquals(PAPER.toArgb(), screenshot().getPixel(tabs.left.toInt(), tabs.top.toInt()))
        ui.runOnUiThread { pane.type("seq 90\n") }
        until { "90" in pane.sheet.text().lines() }
        ui.onNodeWithTag("pc-screen").performTouchInput {
            down(Offset(centerX, height * .2f))
            repeat(10) { moveBy(Offset(0f, height * .05f)) }
            cancel()
        }
        var last = 0
        until {
            Thread.sleep(300)
            val still = pane.sheet.back == last
            last = pane.sheet.back
            still && last > 0
        }
        assertFalse("90" in pane.sheet.text().lines())
        for (under in 0..1) assertFalse(pane.sheet.line(pane.sheet.first + pane.sheet.rows + under).isNullOrEmpty())
        repeat(3) {
            val (back, seen) = pane.sheet.back to pictureOfPc()
            stage("print")
            until { pane.sheet.back == back + 5 }
            assertTrue(seen.sameAs(pictureOfPc()))
        }
        val (parked, kept) = pane.sheet.back to pictureOfPc()
        stage("cut")
        stage("print")
        until { pane.sheet.back == parked + 5 && !shown("pc-waiting") }
        assertTrue(kept.sameAs(pictureOfPc()))
        val back = pane.sheet.back
        ui.onNodeWithTag("pc-screen").performTouchInput { swipeDown() }
        until { pane.sheet.back > back }
        tap("key:ctrl")
        ui.runOnUiThread { pane.type("c") }
        until { pane.sheet.back == 0 && "$ ^C" in pane.sheet.text().lines() }
        assertFalse(pane.ctrl)
        ui.runOnUiThread { pane.type("exit\n") }
        tap("pc-restart")
        until { !pane.exited }
        on {
            addWindow(Place("terminal"))
            window.terminal.show(this, pane.pc, checkNotNull(pane.terminal), "")
        }
        val twin = m.window.terminal.pane as Far
        assertNotSame(pane, twin)
        until { "$" in twin.sheet.text() }
        on { select(0) }
        until { !shown("pc-waiting") && "$" in pane.sheet.text() }
        assertEquals(twin.terminal, pane.terminal)
        ui.runOnUiThread { pane.type("$NAMELESS\n") }
        until { "> $NAMELESS" in pane.sheet.text().lines() }
        tap("terminal-menu")
        tap("menu:ターミナルを終了")
        tap("confirm")
        until { pane.gone }
        tap("pc-new")
        until { pane.terminal != null && "$" in pane.sheet.text() }
        val left = checkNotNull(pane.terminal)
        val terminal = m.window.terminal
        tap("pane-close:${terminal.index}")
        assertEquals(listOf(pane), terminal.background.toList())
        until { ask(pc("list")).rows("pcs").single().text("state") == "closed" }
        tap("pane-background")
        tap("background-end:0")
        tap("confirm")
        until { terminal.background.isEmpty() }
        assertNull(m.layers.notice)
        tap("pane-add")
        await("pc-new")
        val heard = ask(link("wait", "id" to pane.pc))
        assertEquals("open", heard.text("state"))
        assertFalse(heard.rows("terminals").any { it.getLong("id") == left })
        ui.onNodeWithTag("pc-terminal:$left").assertDoesNotExist()
        open("Remote", "pcs")
        tap("pc-menu")
        tap("menu:登録を取り消す")
        tap("confirm")
        until { m.remote.pcs.isEmpty() }
    }

    @Test fun aBotRunsCommandsOnThePcAfterTheyAreApproved() {
        addPc()
        on { layers.clear() }
        val bot = m.shell.rows("bots").first().text("id")
        val still = answering("shell")
        on { openChat(bot) }
        val talk = m.talk(bot)
        val pc = m.remote.pcs.single().text("id")
        until { talk.pc == pc }
        type("message", NAMELESS)
        tap("送信")
        await("pc-ask")
        capture("pc-ask")
        on {
            addWindow()
            closeWindow(0)
        }
        assertFalse(shown("pc-ask"))
        on { openChat(bot) }
        await("pc-ask")
        assertSame(talk, m.talk(bot))
        val routine = change("make", "kind" to "routine", "workspace" to null).text("id")
        for ((key, value) in listOf("bot" to bot, "prompt" to CAT, "enabled" to false)) change("put", "kind" to "routine", "id" to routine, "key" to key, "value" to value)
        on {
            addWindow()
            closeWindow(0)
            runRoutine(bot, routine, "")
        }
        val turn = m.talk(bot)
        assertNotSame(talk, turn)
        await("pc-ask")
        tap("停止")
        until { !turn.running }
        on { openChat(bot, talk.id) }
        await("pc-ask")
        assertSame(talk, m.talk(bot))
        on { addProfile() }
        assertTrue(m.talks.isEmpty())
        on { selectProfile(mine) }
        unlock()
        on { openChat(bot) }
        await("pc-ask")
        assertSame(talk, m.talk(bot))
        tap("pc-allow")
        until { talk.steps.any { it.text("s") == "done" } && talk.asks != null }
        capture("pc-steps")
        tap("停止")
        until { !talk.running }
        assertTrue(talk.history.any { it.text("kind") == "tools" })
        on { settings("AiBehavior") }
        for ((tag, text, used) in listOf(Triple("shell:off", "使わない", ""), Triple("shell:$pc:sh", "t4hz9wqm · sh", pc), Triple("shell:auto", "自動", pc))) {
            tap("menu:AiShell")
            await(tag)
            if (tag == "shell:$pc:sh") capture("ai-shell")
            tap(tag)
            until { ui.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() && talk.pc == used }
        }
        on { settings("AiGithub") }
        await("github-read")
        until { ui.onAllNodesWithText("@q7xk2mvp").fetchSemanticsNodes().isNotEmpty() }
        capture("github-pc")
        for ((name, tag) in listOf("このスマホ" to "github-in", "t4hz9wqm" to "github-read")) {
            tap("menu:AiAccount")
            tap("menu:$name")
            await(tag)
            capture(tag)
        }
        on { layers.clear() }
        on {
            stand(null)
            talk.send(CAT)
            lock()
        }
        until { !talk.running }
        on {
            authentication = mine to null
            verified(true)
        }
        assertEquals(CAT, m.drafts[talk.draft])
        on {
            keep(services().first { it.text("id") == "custom" }, still)
            openChat(bot, talk.id)
            m.talk(bot).send(CAT)
        }
        await("pc-ask")
        val (path, watch) = m.path to link("watch", "chat" to m.talk(bot).id, "after" to 0).toString()
        fun going() = JSONObject(Main.call(path, watch)).optBoolean("running")
        assertTrue(going())
        ui.runOnUiThread { ui.activity.viewModelStore.clear() }
        until { !going() }
    }

    @Test fun aBotAnswersThroughAnAcpAgentOfThePc() {
        addPc()
        on { layers.clear() }
        val service = services().first { it.text("kind") == "agent" }.text("id")
        on { settings("AiModel") }
        tap("service")
        await("service:custom-1")
        tap("service:$service")
        tap("model")
        await("model:y9fz3wqd")
        capture("acp-models")
        tap("model:y9fz3wqd")
        await("effort:ultra")
        tap("effort:ultra")
        until { Seat(m).served().let { listOf(it.id, it.model, it.effort) } == listOf(service, "y9fz3wqd", "ultra") }
        ui.onNodeWithTag("effort:low").assertDoesNotExist()
        capture("acp-settings")
        on { layers.clear() }
        val bot = m.shell.rows("bots").first().text("id")
        on { openChat(bot) }
        type("message", NAMELESS)
        tap("送信")
        until { m.talk(bot).writing.startsWith("吾輩は猫") }
        val writing = ui.onNode(hasText("吾輩は猫", substring = true) and hasAnyAncestor(hasTestTag("history")), true)
        until { runCatching { writing.assertIsDisplayed() }.isSuccess }
        assertTrue(m.talk(bot).running)
        capture("acp-writing")
        until { !m.talk(bot).running }
        assertEquals("", m.talk(bot).fault)
        assertTrue(m.talk(bot).history.last().text("text").startsWith(CAT + NAMELESS))
        capture("acp-answer")
        type("message", CAT)
        tap("送信")
        until { m.talk(bot).writing.isNotEmpty() }
        tap("停止")
        until { !m.talk(bot).running }
        assertTrue(m.talk(bot).history.last().text("text").startsWith("中止しました"))
        stage("view")
        type("message", CAT)
        tap("送信")
        until { !m.talk(bot).running && "このスマホは閲覧のみです" in m.talk(bot).history.last().text("text") }
        stage("edit")
    }

    @Test fun scheduledWorkRunsWhileTheAppIsOpen() {
        ready()
        prefs.edit().remove("last.$mine.tick").commit()
        val ran = mutableListOf<Boolean>()
        ui.runOnUiThread {
            CoroutineScope(Dispatchers.Main).launch {
                assertTrue(Checks.begin(mine))
                try { ran += m.pulse() } finally { Checks.finish(mine) }
                ran += m.pulse()
            }
        }
        until { ran.size == 2 }
        assertEquals(listOf(false, true), ran)
        assertTrue(prefs.getLong("last.$mine.tick", 0) > 0)
    }

    private fun withCalendar(block: (String) -> Unit) {
        val resolver = app.contentResolver
        val account = UUID.randomUUID().toString()
        val uri = Calendars.CONTENT_URI.buildUpon()
            .appendQueryParameter(CalendarContract.CALLER_IS_SYNCADAPTER, "true")
            .appendQueryParameter(Calendars.ACCOUNT_NAME, account)
            .appendQueryParameter(Calendars.ACCOUNT_TYPE, CalendarContract.ACCOUNT_TYPE_LOCAL)
            .build()
        val calendar = resolver.insert(uri, ContentValues().apply {
            put(Calendars.ACCOUNT_NAME, account)
            put(Calendars.ACCOUNT_TYPE, CalendarContract.ACCOUNT_TYPE_LOCAL)
            put(Calendars.OWNER_ACCOUNT, account)
            put(Calendars.NAME, account)
            put(Calendars.CALENDAR_DISPLAY_NAME, account)
            put(Calendars.CALENDAR_COLOR, 0xff487ab1.toInt())
            put(Calendars.CALENDAR_ACCESS_LEVEL, Calendars.CAL_ACCESS_OWNER)
            put(Calendars.CALENDAR_TIME_ZONE, ZoneId.systemDefault().id)
            put(Calendars.VISIBLE, 1)
            put(Calendars.SYNC_EVENTS, 1)
        })!!.lastPathSegment!!
        try { block(calendar) } finally {
            resolver.delete(uri, "_id=? AND account_name=?", arrayOf(calendar, account))
        }
    }

    @Test fun calendarEventsAreWrittenReadAndChanged() = withCalendar { calendar ->
        val resolver = app.contentResolver
        val day = LocalDate.now().plusDays(33)
        val whole = json("title" to CAT, "description" to NAMELESS, "start" to "$day", "due" to "${day.plusDays(1)}")
        val event = writeEvent(resolver, calendar, whole, "")
        assertEquals(whole.with("id" to event, "alarms" to JSONArray()).toString().length, events(resolver, calendar).single().toString().length)
        assertEquals(listOf("$day", "${day.plusDays(1)}"), events(resolver, calendar).single().let { listOf(it.text("start"), it.text("due")) })
        val timed = whole.with("start" to "$day 13:25", "due" to "$day 14:40")
        assertEquals(event, writeEvent(resolver, calendar, timed, event))
        val updated = events(resolver, calendar, setOf(event)).single()
        assertEquals(listOf(CAT, NAMELESS, "$day 13:25", "$day 14:40"), listOf("title", "description", "start", "due").map(updated::text))
        val far = writeEvent(resolver, calendar, whole.with("start" to "${day.plusYears(6)}", "due" to "${day.plusYears(6)}"), "", listOf(10))
        assertEquals(listOf(event, far), events(resolver, calendar).map { it.text("id") })
        assertEquals("[10]", events(resolver, calendar).last().getJSONArray("alarms").toString())
    }

    @Test fun eachRoundOfARepeatingEventIsReadAndChangedAlone() = withCalendar { calendar ->
        val resolver = app.contentResolver
        val day = LocalDate.now()
        fun at(date: LocalDate) = date.atTime(9, 0).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
        val series = resolver.insert(Events.CONTENT_URI, ContentValues().apply {
            put(Events.CALENDAR_ID, calendar.toLong())
            put(Events.TITLE, CAT)
            put(Events.DTSTART, at(day.minusDays(7)))
            put(Events.EVENT_TIMEZONE, ZoneId.systemDefault().id)
            put(Events.DURATION, "PT1H")
            put(Events.RRULE, "FREQ=WEEKLY;COUNT=5")
        })!!.lastPathSegment
        fun rounds(vararg links: String) = events(resolver, calendar, links.toSet()).map { listOf(it.text("id"), it.text("title"), it.text("start"), it.text("due")) }
        val (before, now, later) = listOf(-7L, 0L, 7L).map { "occurrence.${at(day.plusDays(it))}.$series" }
        assertEquals(listOf(listOf(now, CAT, "$day 09:00", "$day 10:00")), rounds())
        assertEquals(listOf(before, now), rounds(before).map { it[0] })
        val moved = json("title" to NAMELESS, "description" to "", "start" to "$day 11:00", "due" to "$day 11:30")
        repeat(2) { assertEquals(now, writeEvent(resolver, calendar, moved, now)) }
        assertEquals(listOf(before, now, later).map { listOf(it, if (it == now) NAMELESS else CAT) }, rounds(before, later).map { it.take(2) }.sortedBy { it[0] })
        assertEquals(listOf(listOf(now, NAMELESS, "$day 11:00", "$day 11:30")), rounds())
    }

    @Test fun aCalendarAndAWorkspaceAreSyncedBothWaysAndLetGo() = withCalendar { calendar ->
        val resolver = app.contentResolver
        val name = resolver.query(Calendars.CONTENT_URI, arrayOf(Calendars.CALENDAR_DISPLAY_NAME), "_id=?", arrayOf(calendar), null)!!.use { it.moveToFirst(); it.getString(0) }
        val space = change("new_workspace").text("id")
        change("rename_workspace", "id" to space, "text" to "m5zx82")
        val day = LocalDate.now().plusDays(2)
        val event = writeEvent(resolver, calendar, json("title" to CAT, "description" to "", "start" to "$day 14:00", "due" to "$day 15:00"), "")
        fun tasks() = ask(native("home")).rows("tasks")
        open("Sync", "calendar")
        tap("calendar-start")
        until { ui.onAllNodes(hasTestTag("calendar-sync")).fetchSemanticsNodes().isNotEmpty() }
        val first = ui.onAllNodes(SemanticsMatcher("calendar of a pair") { it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith("calendar-list:") == true }).fetchSemanticsNodes().single().config[SemanticsProperties.TestTag]
        if (first != "calendar-list:$calendar") {
            tap(first)
            tap("menu:$name")
        }
        tap("calendar-space:$calendar")
        tap("menu:m5zx82")
        capture("calendar")
        tap("calendar-sync")
        until { tasks().any { it.text("title") == CAT } }
        val task = tasks().single { it.text("title") == CAT }.text("id")
        val form = ask(native("edit", "kind" to "task", "id" to task)).obj("values")
        assertEquals(listOf("$day 14:00", "$day 15:00", space), listOf("start", "due", "workspace").map(form::text))
        ask(native("save", "kind" to "task", "id" to task, "original" to form, "values" to form.with("title" to NAMELESS)))
        tap("calendar-sync")
        until { events(resolver, calendar).single().text("title") == NAMELESS }
        tap("calendar-sync")
        assertEquals(1, tasks().size)
        assertEquals(event, events(resolver, calendar).single().text("id"))
        tap("calendar-remove:$calendar")
        capture("calendar-remove")
        tap("confirm")
        until { !shown("calendar-list:$calendar") }
        assertFalse(shown("calendar-sync"))
        assertEquals(1, tasks().size)
        assertEquals(1, events(resolver, calendar).size)
    }

    private fun promoted(): Boolean {
        on { offerAi() }
        return shown("ai-promo-open")
    }

    @Test fun theAiPromoOpensTheChatUntilItIsHidden() {
        assertTrue(promoted())
        capture("ai-promo")
        tap("ai-promo-open")
        until { m.window.place.kind == "bot" }
        assertFalse(promoted())
        on { window.go(Place("home")) }
        assertTrue(promoted())
        tap("ai-promo-cancel")
        assertFalse(m.base.optBoolean("aiPromoHidden"))
        assertTrue(promoted())
        change("hide_ai_promo", "on" to true)
        tap("ai-promo-cancel")
        until { m.base.optBoolean("aiPromoHidden") }
        hidePromo(false)
        assertTrue(promoted())
        tap("ai-promo-never")
        until { m.base.optBoolean("aiPromoHidden") }
        tap("ai-promo-cancel")
        assertFalse(promoted())
        hidePromo(false)
        assertTrue(promoted())
        tap("ai-promo-local")
        until { m.window.place.kind == "bot" && Seat(m).served().id == "local" }
        until { m.talk(m.base.text("mainBotId")).seat.served().id == "local" }
    }

    private fun hidePromo(on: Boolean) {
        change("hide_ai_promo", "on" to on)
        until { m.base.optBoolean("aiPromoHidden") == on }
    }
}
