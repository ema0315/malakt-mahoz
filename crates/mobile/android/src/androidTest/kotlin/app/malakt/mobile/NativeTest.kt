package app.malakt.mobile

import android.Manifest
import android.app.Instrumentation
import android.app.Notification
import android.app.NotificationManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.media.AudioManager
import android.media.ToneGenerator
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.util.Base64
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inspector.WindowInspector
import android.webkit.WebView
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.test.*
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.width
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.net.ServerSocket
import java.net.Socket
import java.net.URI
import java.time.LocalDate
import java.time.ZoneId
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import javax.crypto.spec.SecretKeySpec
import kotlin.math.abs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

private val Terminal.console get() = pane as Console

open class NativeTest : Screens() {
    @Test fun aTaskStaysAfterTheScreenIsMadeAgain() {
        tap("メニュー")
        tap("ワークスペースを追加")
        name("t9xw4d")
        val space = m.shell.rows("workspaces").single { it.text("name") == "t9xw4d" }.text("id")
        capture("menu")
        tap("space:$space")
        writeATask(CAT)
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

    @Test fun theAssigneesOfATaskUnfoldAndFold() {
        val person = change("make", "kind" to "person", "workspace" to null).text("id")
        change("put", "kind" to "person", "id" to person, "key" to "name", "value" to "w8dk3r")
        val id = write(CAT)
        on { window.task = id }
        tap("p-people")
        await("p-as:w8dk3r")
        tap("p-people")
        until { !shown("p-as:w8dk3r") }
    }

    @Test fun aHeadingStaysAtTheTopOfItsCard() {
        assertEquals(0, Stick.lift(8, 300, 30, 4))
        assertEquals(1, Stick.lift(3, 300, 30, 4))
        assertEquals(269, Stick.lift(-265, 300, 30, 4))
        assertEquals(270, Stick.lift(-280, 300, 30, 4))
    }

    @Test fun aLayerWaitsForItsContents() = runBlocking<Unit> {
        val arrival = Arrival()
        arrival.left = 1
        val opened = launch(Dispatchers.Default) { arrival.wait(60_000) }
        delay(100)
        assertTrue(opened.isActive)
        arrival.left = 0
        Snapshot.sendApplyNotifications()
        withTimeout(2_000) { opened.join() }
    }

    @Test fun theLocalNetworkIsToldFromTheInternet() {
        for (host in listOf("10.7.3.9", "100.64.7.3", "100.127.7.3", "169.254.7.3", "172.16.7.3", "172.31.7.3", "192.168.7.3", "[fd7a:7::3]", "[fe80::7]", "q7xk2mvp", "q7xk2mvp.local", "q7xk2mvp.ts.net")) {
            assertTrue(host, onLan("http://$host:4173/v1"))
        }
        for (host in listOf("localhost", "127.0.0.1", "[::1]", "100.63.7.3", "100.128.7.3", "172.15.7.3", "172.32.7.3", "192.167.7.3", "q7xk2mvp.example")) {
            assertFalse(host, onLan("http://$host:4173/v1"))
        }
        assertFalse(onLan(planEndpoint))
        assertFalse(onLan(pcAgent))
    }

    @Test fun aNameThatPointsToTheLocalNetworkIsOnIt() {
        assertTrue(reachesLan("https://q7xk2mvp.example") { listOf("192.168.7.3") })
        assertTrue(reachesLan("https://q7xk2mvp.example") { listOf("fd7a:7::3") })
        assertFalse(reachesLan("https://q7xk2mvp.example") { listOf("203.0.113.7") })
    }

    @Test fun savedServicesAreListedByEndpoint() {
        val kept = Connections(app.getSharedPreferences("r5mt28", Context.MODE_PRIVATE))
        kept.write("option.local.q7xk2mvp", Connection("https://r5mt28.local:4173", "xn3v7k", provider = "local"))
        assertEquals(listOf("https://r5mt28.local:4173"), kept.endpoints)
        kept.write("option.local.q7xk2mvp", null)
        assertEquals(emptyList<String>(), kept.endpoints)
        assertFalse(kept.paired)
    }

    @Test fun aRemovedRowStaysInItsPlaceWhileItFolds() {
        fun ids(rows: List<Rolled<Int>>) = rows.map { it.id to it.state.targetState }
        val start = roll(emptyList(), listOf("a" to 1, "b" to 2, "c" to 3), true)
        assertTrue(start.all { it.state.isIdle && it.state.currentState })
        val next = roll(start, listOf("a" to 1, "c" to 3, "d" to 4), false)
        assertEquals(listOf("a" to true, "b" to false, "c" to true, "d" to true), ids(next))
        assertFalse(next.last().state.currentState)
        assertEquals(listOf("a" to true, "b" to true, "c" to true), ids(roll(next, listOf("a" to 1, "b" to 2, "c" to 3), false).take(3)))
    }

    @Test fun aPaneIsSearchedAndTheTabStaysAsItWas() {
        on {
            window.go(Place("list", "all"))
            window.terminal.console.fill("tasks")
            shortcut(keyText("新しいタブ"))
        }
        type("pane-search", "タイマー")
        ui.onNodeWithTag("menu:ホーム").assertDoesNotExist()
        tap("dialog-close")
        assertEquals(1, m.windows.size)
        assertEquals("tasks", m.window.terminal.console.input.text)
    }

    @Test fun aPickedPaneOpensInANewTab() {
        on { pickPane() }
        capture("pane-picker")
        tap("menu:タイマー")
        until { m.windows.size == 2 && m.window.place.kind == "timer" }
    }

    private fun aListAndATimer() {
        write(CAT)
        on {
            window.go(Place("list", "all"))
            window.ask("all", json("q" to "吾輩"))
            addWindow(Place("timer"))
        }
    }

    @Test fun aTabIsNamedAndItsNameIsCleared() {
        aListAndATimer()
        hold("tab:0")
        tap("menu:名前を変更")
        name("d3nx8b")
        assertEquals("d3nx8b", m.windows[0].name)
        on { naming = "tab:${windows[0].key}" }
        name("")
        assertEquals("", m.windows[0].name)
    }

    @Test fun tabsComeBackInTheirOrderWithNamesAndFilters() {
        aListAndATimer()
        on {
            windows[0].terminal.console.fill("tasks")
            naming = "tab:${windows[0].key}"
        }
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
    }

    @Test fun closingATabShowsTheOneBesideIt() {
        aListAndATimer()
        on { moveWindow(1, 0) }
        tap("tab-close:0")
        assertEquals(Place("list", "all"), m.window.place)
        ui.onAllNodesWithText(CAT).onFirst().assertExists()
    }

    private fun hold(tag: String) {
        openPanes(tag)
        reach(tag).performTouchInput { longClick() }
        ui.waitForIdle()
    }

    private fun threeTerminals(): Terminal {
        on {
            window.go(Place("terminal"))
            repeat(2) { window.terminal.add(Console()) }
        }
        return m.window.terminal
    }

    private fun Terminal.gather(vararg gathered: Int): Int {
        val tabs = gathered.map { panes[it].id }
        val row = strip
        on {
            row.run(json("strip" to "new", "tab" to tabs.first()))
            val group = row.groups.single().getInt("id")
            row.run(json("strip" to "rename", "group" to group, "name" to "k7vq2m"))
            for (tab in tabs.drop(1)) row.run(json("strip" to "join", "tab" to tab, "group" to group))
        }
        return row.groups.single().getInt("id")
    }

    @Test fun terminalsAreAddedAndGatheredInANewGroup() {
        on { window.go(Place("terminal")) }
        repeat(2) {
            tap("pane-add")
            tap("pane-here")
        }
        val terminal = m.window.terminal
        assertEquals(3, terminal.panes.size)
        hold("pane:0")
        tap("menu:新しいグループに追加")
        name("k7vq2m")
        assertEquals("k7vq2m", terminal.strip.groups.single().text("name"))
        assertEquals(listOf(terminal.panes[0].id), terminal.strip.groups.single().strings("tabs"))
    }

    @Test fun aTerminalJoinsAGroupBesideItsLastTab() {
        val terminal = threeTerminals()
        val (first, second, third) = terminal.panes.map { it.id }
        terminal.gather(0)
        hold("pane:2")
        tap("menu:グループに追加")
        tap("menu:k7vq2m")
        assertEquals(listOf(first, third, second), terminal.panes.map { it.id })
        assertEquals(third, terminal.pane.id)
        capture("terminal-group")
    }

    @Test fun aGroupOfTerminalsIsColored() {
        val terminal = threeTerminals()
        val group = terminal.gather(0, 2)
        hold("group:$group")
        tap("menu:色")
        tap("menu:青緑")
        assertEquals("teal", terminal.strip.groups.single().text("color"))
    }

    @Test fun aFoldedGroupHidesItsTerminalsAndIsPassedOver() {
        val terminal = threeTerminals()
        val second = terminal.panes[1].id
        val group = terminal.gather(0, 2)
        tap("group:$group")
        assertEquals(second, terminal.pane.id)
        ui.onNodeWithTag("pane:0").assertDoesNotExist()
        ui.onNodeWithTag("group-count:$group", useUnmergedTree = true).assertExists()
        capture("terminal-group-folded")
        on { shortcut(keyText("次のターミナル")) }
        assertEquals(second, terminal.pane.id)
        tap("group:$group")
        ui.onNodeWithTag("pane:0").assertExists()
    }

    @Test fun aGroupIsClosedWithoutTheTerminalThatLeftIt() {
        val terminal = threeTerminals()
        val (first, second, third) = terminal.panes.map { it.id }
        val group = terminal.gather(0, 2)
        hold("pane:0")
        tap("menu:グループから外す")
        assertEquals(listOf(third), terminal.strip.groups.single().strings("tabs"))
        hold("group:$group")
        tap("menu:グループを閉じる")
        assertEquals(setOf(first, second), terminal.panes.map { it.id }.toSet())
        assertTrue(terminal.strip.groups.isEmpty())
    }

    @Test fun terminalsStayWhenTheirGroupIsTakenApart() {
        val terminal = threeTerminals()
        val group = terminal.gather(0)
        hold("group:$group")
        tap("menu:グループを解除")
        assertTrue(terminal.strip.groups.isEmpty() && terminal.panes.size == 3)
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
        tap("pane-here")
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

    @Test fun aTerminalAndAPageStandInOneRow() {
        on { window.go(Place("terminal")) }
        val terminal = m.window.terminal
        type("terminal-input", "k92cvb")
        tap("pane-add")
        tap("pane-page")
        assertEquals(listOf("terminal", "browser"), terminal.panes.map { it.kind })
        until { m.window.place == Place("browser") && shown("browser-url") }
        capture("terminal-and-page")
        tap("pane:0")
        until { m.window.place == Place("terminal") && shown("terminal-input") }
        on { window.go(Place("browser")) }
        assertEquals(1, terminal.index)
        tap("pane-close:1")
        assertEquals(listOf("terminal"), terminal.panes.map { it.kind })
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

    @Test fun theDescriptionComesBeforeThePropertiesAndTheCommentBoxFollowsTheButtons() {
        val task = write(CAT)
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        await("compose")
        ready()
        val tops = listOf("description", "p-status", "compose", "subtask-input").map { ui.onNodeWithTag(it, useUnmergedTree = true).fetchSemanticsNode().positionInRoot.y }
        assertEquals(tops.sorted(), tops)
        ui.onNodeWithContentDescription("コメントを付けて状態を変更").assertDoesNotExist()
    }

    @Test fun aPartOfTheDescriptionGetsAComment() {
        val task = write(CAT)
        change("description", "id" to task, "text" to NAMELESS)
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        reach("description-quote")
        ui.onAllNodesWithText(NAMELESS).onFirst().performTouchInput { longClick(center.copy(x = 11.dp.toPx())) }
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

    @Test fun aLongTaskShowsItsSoughtCommentAndKeepsWhatIsTyped() {
        val task = write(CAT)
        val comments = List(20) { change("comment", "id" to task, "body" to NAMELESS).text("id") }
        on {
            window.go(Place("list", "all"))
            window.comment = comments[10]
            window.task = task
        }
        ready()
        ui.onNodeWithTag("comment:${comments[10]}").assertIsDisplayed()
        for (comment in comments) ui.onNodeWithTag("comment:$comment").assertExists()
        type("composer", CAT)
        change("comment", "id" to task, "body" to CAT)
        until { ui.onAllNodesWithText(CAT, useUnmergedTree = true).fetchSemanticsNodes().size >= 3 }
        assertEquals(CAT, m.drafts["comment:$task"])
        tap("comment-send")
        until { m.drafts["comment:$task"].isEmpty() }
        assertEquals(22, ask(screen("task", "id" to task)).rows("timeline").count { it.text("body").isNotEmpty() })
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
        assertEquals(1, ui.onAllNodesWithText("GitHub に接続していません").fetchSemanticsNodes().size)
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
        ui.onNode(hasText("「$CAT」", substring = true), true).assertExists()
        tap("confirm")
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
        ui.onNode(hasText("優先度") and hasAnyAncestor(hasTestTag("filter:priority")), useUnmergedTree = true).assertIsDisplayed()
        tap("filter:priority")
        tap("menu:高")
        await("clear:優先度")
        tap("clear:優先度")
        until { !shown("clear:優先度") }
        val first = ask(screen("list", "scope" to "all")).strings("visible").first()
        on { window.picked.add(first) }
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
        val talk = m.talk(mainBot())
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
        tap("confirm")
        until { title() == NAMELESS }
    }

    @Test fun aCopiedLinkIsTickedForAMomentAndAgainOnTheNextTap() {
        val task = write(CAT)
        on { window.task = task }
        fun ticked() = ui.onNodeWithTag("リンクをコピー").fetchSemanticsNode().config.contains(SemanticsProperties.StateDescription)
        await("リンクをコピー")
        for (round in 1..2) {
            tap("リンクをコピー")
            until { ticked() }
            until { !ticked() }
        }
    }

    @Test fun aPluginIsApprovedAndItsActionsAreAdded() {
        val task = write(CAT)
        on { settings("Plugins") }
        tap("plugin-switch:bundled")
        tap("plugin-approve")
        until { ask(screen("task", "id" to task)).rows("plugins").isNotEmpty() }
        capture("plugins")
        assertEquals("copy", ask(screen("task", "id" to task)).rows("plugins").first().rows("actions").first().text("id"))
        assertTrue("task-markdown__checklist" in ask(native("console", "line" to "tools")).text("output"))
    }

    @Test fun theColumnOfAPluginCountsTheSubtasks() {
        val task = write(CAT)
        ask(native("plugin", "command" to "enable", "values" to json("id" to "bundled")))
        change("subtask", "id" to task, "text" to NAMELESS)
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodes(hasText("サブタスク", substring = true), true).fetchSemanticsNodes().any { "0/1" in it.config[SemanticsProperties.Text].joinToString() } }
        capture("columns")
    }

    private fun runInTheTerminal(line: String): String {
        on { window.go(Place("terminal")) }
        type("terminal-input", line)
        tap("terminal-run")
        val terminal = m.window.terminal
        until { !terminal.pane.busy && '\n' in terminal.console.output }
        return terminal.console.output
    }

    @Test fun theOutputOfACommandGoesToTheNextOne() {
        write(CAT)
        val printed = runInTheTerminal("tasks | grep 吾輩")
        assertTrue(printed, "吾輩" in printed.substringAfter('\n'))
        capture("terminal")
    }

    @Test fun ghRunsInTheTerminal() {
        runInTheTerminal("gh --version")
        until { "gh version" in m.window.terminal.console.output }
    }

    @Test fun aTicketFinishesItsTask() {
        val made = ask(native("console", "line" to "add 吾輩")).text("created")
        val issued = JSONObject(ask(native("console", "line" to "issue_ticket ${json("task_id" to made)}")).text("output")).getString("ticket")
        assertTrue("吾輩" in ask(native("console", "line" to "ticket $issued")).text("output"))
        ask(native("console", "line" to "redeem $issued --message $NAMELESS"))
        assertEquals("completed", ask(screen("task", "id" to made)).obj("status").text("id"))
    }

    private fun namedBot(): String {
        val bot = change("new_bot").text("id")
        change("rename_bot", "id" to bot, "text" to "h6zm9r")
        change("put", "kind" to "bot", "id" to bot, "key" to "instructions", "value" to NAMELESS)
        return bot
    }

    @Test fun aBotIsAddedFromTheMenuAndItsBackgroundIsRead() {
        tap("メニュー")
        tap("bot を追加")
        name("h6zm9r")
        val bot = m.shell.rows("bots").single { it.text("name") == "h6zm9r" }.text("id")
        change("put", "kind" to "bot", "id" to bot, "key" to "instructions", "value" to NAMELESS)
        change("put", "kind" to "bot", "id" to bot, "key" to "background", "value" to "fade:#303054,#627ba1 sparkle:#ffeecc,shape=star,count=18")
        val look = ask(screen("talk", "bot" to bot)).obj("look").rows("layers")
        assertEquals("fade", look.first().text("kind"))
        assertEquals("backdrop/star", look.last().text("shape"))
    }

    @Test fun theModelsOfAServiceAreRead() {
        val still = answering("cat")
        assertEquals(listOf("xn3v7k"), ask(native("models", "values" to still.json())).rows("models").map { it.text("id") })
    }

    @Test fun aBotAnswersAndItsChatsAreKept() {
        val bot = namedBot()
        answering("cat")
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
    }

    @Test fun theListOfChatsFoldsBySwipeShadeAndButton() {
        val bot = namedBot()
        on { openChat(bot) }
        val place = m.window.place
        val gone = { until { ui.onAllNodesWithTag("chats").fetchSemanticsNodes().isEmpty() } }
        tap("会話の一覧")
        await("chats")
        ready()
        ui.onNodeWithTag("chats").performTouchInput { swipeRight() }
        ready()
        ui.onNodeWithTag("chats").assertIsDisplayed()
        ui.onNodeWithTag("chats").performTouchInput { swipeLeft() }
        gone()
        tap("会話の一覧")
        await("chats")
        ready()
        ui.onNodeWithTag("chats-shade").performTouchInput { click(centerRight - Offset(8f, 0f)) }
        gone()
        tap("会話の一覧")
        await("chats")
        ready()
        tap("会話の一覧")
        gone()
        assertEquals(place, m.window.place)
        assertFalse(m.window.menu)
    }

    @Test fun theButtonsAboveAChatDoNotOverlap() {
        val bot = namedBot()
        on { openChat(bot) }
        change("put", "kind" to "settings", "id" to "", "key" to "AiAutoRun", "value" to true)
        reach("auto")
        val bar = listOf("会話の一覧", "bot-pill", "auto", "新しいチャット", "chat-menu").map { ui.onNodeWithTag(it).fetchSemanticsNode().boundsInRoot }
        bar.zipWithNext { left, right -> assertTrue("$bar", left.right <= right.left) }
    }

    @Test fun aBotIsEditedInTheAiSettingsOfItsChat() {
        val bot = namedBot()
        on { openChat(bot) }
        tap("bot-pill")
        tap("menu:bot を編集")
        await("bot-delete:$bot")
        assertEquals("bot", m.talk(bot).page)
        tap("チャットに戻る")
        await("bot-pill")
        assertEquals("", m.talk(bot).page)
    }

    @Test fun aRoutineRunsInAChatOfItsBot() {
        val bot = namedBot()
        answering("cat")
        val routine = change("make", "kind" to "routine", "workspace" to null).text("id")
        for ((key, value) in listOf("bot" to bot, "name" to "t4hz9w", "prompt" to NAMELESS, "enabled" to false)) change("put", "kind" to "routine", "id" to routine, "key" to key, "value" to value)
        on { automation("routine", "") }
        tap("routine-run:$routine")
        until { !m.talk(bot).running && m.talk(bot).id.isNotEmpty() }
        assertEquals("", m.talk(bot).fault)
        val told = m.talk(bot).history.map { it.text("kind") to it.text("text") }
        assertEquals(listOf("note" to "ルーティン「t4hz9w」", "bot" to CAT), told.filter { it.first != "time" })
    }

    private fun aPluginThatFails(): JSONObject {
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
        return made
    }

    @Test fun thePlaceAndTheWordsOfAPluginAreShown() {
        val made = aPluginThatFails()
        open("Plugins", "plugin-menu:${made.text("id")}")
        tap("plugin-menu:${made.text("id")}")
        tap("menu:詳細")
        await("plugin-about")
        ui.onNode(hasText(NAMELESS) and hasAnyAncestor(hasTestTag("plugin-about")), true).assertExists()
        ui.onNode(hasText(made.text("folder")) and hasAnyAncestor(hasTestTag("plugin-about")), true).assertExists()
        capture("plugin-about")
    }

    @Test fun aPluginThatFailsLeavesTheListOpen() {
        aPluginThatFails()
        on { window.go(Place("list", "all")) }
        await("list-faults")
        ui.onNode(hasText("「w8dk3r」を作れませんでした", substring = true), true).assertExists()
        ui.onAllNodesWithText(CAT, useUnmergedTree = true).onFirst().assertExists()
        capture("fault-list")
    }

    @Test fun aPluginThatFailsLeavesTheTaskOpen() {
        aPluginThatFails()
        on { window.go(Place("list", "all")) }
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
        on { m.undo() }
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
        on { m.undo() }
        until { files() == listOf(file) }
        fun status() = ask(screen("task", "id" to task)).obj("status").text("label")
        val before = status()
        tap("p-status")
        tap("menu:進行中")
        until { status() == "進行中" }
        on { layers.hush() }
        ui.onNodeWithTag("title").performTouchInput { longClick() }
        tap("menu:元に戻す")
        tap("confirm")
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

    @Test fun aLinkToAnAttachedFileOpensTheFile() {
        val task = write(CAT)
        val note = File(app.cacheDir, "g3k4v.txt").apply { writeText(NAMELESS) }
        val file = ask(native("attach", "id" to task, "path" to note.path, "schedule" to false)).text("id")
        change("comment", "id" to task, "body" to "[g3k4v.txt](malakt-mahoz://attachment/$file)", "review" to false)
        on {
            window.go(Place("list", "all"))
            window.task = task
        }
        val opened = AtomicReference<Intent>()
        val viewer = object : Instrumentation.ActivityMonitor() {
            override fun onStartActivity(intent: Intent) = Instrumentation.ActivityResult(0, null).also { opened.set(intent) }
        }
        runner.addMonitor(viewer)
        try {
            tap("chip:g3k4v.txt")
            until { opened.get() != null }
        } finally {
            runner.removeMonitor(viewer)
        }
        assertEquals(Intent.ACTION_VIEW, opened.get().action)
        assertEquals(NAMELESS, app.contentResolver.openInputStream(opened.get().data!!)!!.use { it.readBytes().decodeToString() })
    }

    private fun echoing(): Talk {
        answering("echo")
        return chatOf(mainBot())
    }

    private fun askFor(tool: String, id: String) {
        type("message", json("tool" to tool, "args" to json("id" to id)).toString())
        tap("送信")
    }

    private fun answered(talk: Talk) {
        assertEquals("", talk.fault)
        assertEquals("bot", talk.history.last().text("kind"))
    }

    private fun left() = ask(screen("list", "scope" to "all")).rows("rows").map { it.text("id") }

    private fun askBefore(tool: String) {
        val rule = json("operation" to tool, "level" to "ask").toString()
        change("put", "kind" to "settings", "id" to "", "key" to "AiAutonomy", "value" to rule)
    }

    private fun deleteAlways(talk: Talk) {
        askBefore("delete_task")
        val task = write(CAT)
        askFor("delete_task", task)
        await("pc-ask")
        assertTrue(task in left())
        capture("confirm")
        tap("pc-always")
        until { !talk.running && task !in left() }
        answered(talk)
    }

    @Test fun aKindThatIsAlwaysAllowedIsNotAskedAgain() {
        val talk = echoing()
        deleteAlways(talk)
        val task = write(NAMELESS)
        askFor("delete_task", task)
        until { !talk.running && task !in left() }
        answered(talk)
    }

    @Test fun aKindThatIsAlwaysAllowedDoesNotAllowAnother() {
        askBefore("delete_ai_bot")
        val other = change("new_bot").text("id")
        val talk = echoing()
        deleteAlways(talk)
        askFor("delete_ai_bot", other)
        await("pc-ask")
        assertTrue(m.shell.rows("bots").any { it.text("id") == other })
        tap("pc-deny")
        until { !talk.running && talk.asks == null }
        answered(talk)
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

    @Test fun aChatIsLaidOutAtItsEndOrAtTheReadingPlaceFromTheFirstFrame() {
        answering("react")
        val bot = mainBot()
        on { openChat(bot) }
        await("message")
        for (text in listOf("q7xk2m", "k92cvb", "x84jmw")) say(bot, List(24) { text }.joinToString("\n"))
        val chat = m.talk(bot).id
        for ((kept, first) in listOf(null to false, "0.0" to true)) {
            on { window.go(Place()) }
            ui.runOnUiThread { prefs.edit().putString("spot.$mine.$chat", kept).commit() }
            ui.mainClock.autoAdvance = false
            ui.runOnUiThread { m.openChat(bot, chat) }
            ui.waitUntil(WAIT) {
                ui.mainClock.advanceTimeByFrame()
                shown("history")
            }
            assertEquals(first, ui.onAllNodesWithText("q7xk2m", true).fetchSemanticsNodes().isNotEmpty())
            ui.mainClock.autoAdvance = true
            ready()
            assertEquals(first, shown("to-bottom"))
        }
    }

    @Test fun theKeyOfThePcIsDecryptedOnceUntilItChanges() {
        val key = SecretKeySpec(ByteArray(32), "AES")
        var opened = 0
        val kept = Connections(prefs) { key.also { opened += 1 } }
        for (secret in listOf("q7xk2m", "k92cvb")) {
            kept.linkKey = secret
            opened = 0
            repeat(3) { assertEquals(secret, kept.linkKey) }
            assertEquals(1, opened)
        }
        prefs.edit().remove("link.key").commit()
    }

    @Test fun aMessageIsRewrittenInItsBubbleAndTheReadingPlaceIsKept() {
        answering("react")
        val bot = mainBot()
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
        ui.onAllNodesWithTag("said-me").onFirst().performTouchInput { longClick(centerRight - Offset(3.dp.toPx(), 0f)) }
        tap("menu:編集")
        await("rewrite")
        capture("rewrite")
        tap("rewrite-cancel")
        until { !shown("rewrite") }
        ui.onAllNodesWithTag("said-me").onFirst().performTouchInput { longClick(centerRight - Offset(3.dp.toPx(), 0f)) }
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

    @Test fun theChatGlidesPartOfTheWayToTheEndInEachFrame() {
        assertEquals(1f, Glide.step(0.5f, .016f))
        assertEquals(1f, Glide.step(1f, .016f))
        assertTrue(Glide.step(100f, .016f) in 1f..50f)
        assertEquals(Glide.step(100f, .034f), Glide.step(100f, 1f))
    }

    @Test fun theEndIsFollowedAndTheReadingPlaceIsKeptWhileTheBotAnswers() {
        answering("cat")
        val bot = mainBot()
        on { openChat(bot) }
        await("message")
        for (text in listOf("q7xk2m", "k92cvb")) say(bot, List(24) { text }.joinToString("\n"))
        assertFalse(shown("to-bottom"))
        ui.onAllNodesWithTag("said-bot").onLast().assertIsDisplayed()
        ui.onNodeWithTag("history").performScrollToIndex(0)
        await("to-bottom")
        on { talk(bot).writing = CAT }
        ui.waitForIdle()
        assertTrue(shown("to-bottom"))
        ui.onAllNodesWithTag("said-me").onFirst().assertIsDisplayed()
        on { talk(bot).writing = "" }
    }

    @Test fun aChatOfADeletedBotWaitsForAnotherBot() {
        answering("cat")
        val old = change("new_bot").text("id")
        val next = namedBot()
        on { openChat(old) }
        await("message")
        say(old, "q7xk2m")
        val chat = m.talk(old).id
        on { window.go(Place()) }
        change("delete_bot", "id" to old)
        val main = mainBot()
        on { openChat(main) }
        tap("会話の一覧")
        tap("chat:$chat")
        until { m.talk(main).id == chat && m.talk(main).gone }
        on {
            addWindow(Place("bot", main))
            openChat(main, chat)
        }
        until { m.talk(main, m.windows[1]).gone }
        on {
            addWindow(Place("bot", main))
            openChat(main, chat)
        }
        until { m.talk(main, m.windows[2]).gone }
        on { openChat(next) }
        await("message")
        say(next, "吾輩は猫である。")
        val apart = m.talk(next).id
        on { select(0) }
        await("bot-again")
        type("message", "k92cvb")
        ui.onNodeWithTag("送信").performClick()
        ui.waitForIdle()
        assertFalse(m.talk(main).running)
        capture("bot-gone")
        tap("bot-again")
        tap("menu:h6zm9r")
        until { m.window.place.id == next && m.talk(next).id == chat && m.talk(next).form != null }
        assertFalse(shown("bot-again"))
        assertEquals("k92cvb", m.drafts[m.talk(next).draft])
        until { m.windows[1].place.id == next && m.talk(next, m.windows[1]).id == chat && !m.talk(next, m.windows[1]).gone }
        assertNotEquals(chat, apart)
        assertEquals(apart, m.talk(next, m.windows[2]).id)
        assertEquals(next, m.windows[2].place.id)
        tap("送信")
        until { !m.talk(next).running && m.talk(next).history.count { it.text("kind") == "bot" } == 2 }
    }

    @Test fun aMessageHasItsOwnThreadBesideTheChat() {
        answering("cat")
        val bot = mainBot()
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
        ready()
        ui.onNodeWithTag("thread-root").performTouchInput { swipeRight() }
        until { talk.branch == null && !shown("thread") }
        assertFalse(m.window.menu)
    }

    @Test fun aThreadDraftKeptByPositionOpensAfterARestart() {
        answering("cat")
        val bot = mainBot()
        on { openChat(bot) }
        await("message")
        say(bot, "q7xk2m")
        val talk = m.talk(bot)
        val of = talk.of(talk.history.last { it.text("kind") == "bot" })
        assertTrue(of.seat.isNotEmpty())
        on {
            drafts["chat:${of.chat}/${of.at}"] = "k92cvb"
            drafts.save()
            drafts.load(profile)
            talk.load()
        }
        until { m.drafts["chat:${of.key}"] == "k92cvb" }
        assertEquals("", m.drafts["chat:${of.chat}/${of.at}"])
        ui.onAllNodesWithTag("said-bot").onFirst().performTouchInput { longClick(center) }
        tap("menu:スレッド")
        await("thread-root")
        ui.onNode(hasTestTag("message") and hasAnyAncestor(hasTestTag("thread"))).assert(hasText("k92cvb"))
    }

    @Test fun aSentMessageLeavesTheFieldThoughTheKeyboardStillMovesTheCaret() {
        answering("cat")
        val bot = mainBot()
        on { openChat(bot) }
        type("message", "q7xk2m")
        val field = ui.onNodeWithTag("message").fetchSemanticsNode().config
        val send = ui.onNodeWithTag("送信").fetchSemanticsNode().config
        ui.runOnUiThread {
            send[SemanticsActions.OnClick].action!!()
            field[SemanticsActions.SetSelection].action!!(0, 0, false)
        }
        until { !m.talk(bot).running && m.talk(bot).history.any { it.text("text") == "q7xk2m" } }
        assertEquals("", ui.onNodeWithTag("message").fetchSemanticsNode().config[SemanticsProperties.EditableText].text)
    }

    private fun say(bot: String, text: String) {
        type("message", text)
        tap("送信")
        until { !m.talk(bot).running }
        assertEquals("", m.talk(bot).fault)
    }

    @Test fun theLockScreenStandsInTheMiddleWithoutTheIconOfTheApp() {
        change("app_icon", "icon" to "squirrel")
        on {
            authentication = mine to true
            verified(true)
        }
        on { lock() }
        ui.onNodeWithTag("unlock").assertIsDisplayed()
        ui.onNodeWithTag("app-mark-icon", true).assertDoesNotExist()
        val top = ui.onNodeWithTag("app-mark", true).fetchSemanticsNode().boundsInRoot.top
        val bottom = ui.onNodeWithTag(if (shown("profile")) "profile" else "unlock").fetchSemanticsNode().boundsInRoot.bottom
        val room = ui.onRoot().fetchSemanticsNode().boundsInRoot
        assertEquals(room.center.y, (top + bottom) / 2, with(ui.density) { 4.dp.toPx() })
        unlock()
    }

    @Test fun theBotOfTheLockScreenBobsAsOnTheComputer() {
        fun phone(command: String) = ParcelFileDescriptor.AutoCloseInputStream(runner.uiAutomation.executeShellCommand(command)).use { it.readBytes().decodeToString().trim() }
        val speed = "global animator_duration_scale"
        val before = phone("settings get $speed")
        try {
            phone("settings put $speed 1")
            on { Look.still = false }
            until { !Look.still }
            on {
                authentication = mine to true
                verified(true)
            }
            ui.mainClock.autoAdvance = false
            ui.runOnUiThread { m.lock() }
            ui.waitUntil(WAIT) {
                ui.mainClock.advanceTimeByFrame()
                shown("lock-bot")
            }
            val tops = (1..28).map {
                ui.mainClock.advanceTimeBy(100)
                ui.onNodeWithTag("lock-bot", true).fetchSemanticsNode().boundsInRoot.top
            }
            with(ui.density) {
                assertEquals(24.5.dp.toPx(), tops.max() - tops.min(), 2.dp.toPx())
                val face = ui.onNodeWithTag("lock-bot", true).fetchSemanticsNode().size
                assertEquals(102.dp.toPx(), face.width.toFloat(), 1f)
                val shadow = ui.onNodeWithTag("lock-shadow", true).fetchSemanticsNode().size
                assertEquals(58.dp.toPx(), shadow.width.toFloat(), 1f)
            }
            ui.mainClock.autoAdvance = true
            unlock()
        } finally {
            ui.mainClock.autoAdvance = true
            phone(if (before == "null") "settings delete $speed" else "settings put $speed $before")
        }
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
        val bot = mainBot()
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
        val bot = mainBot()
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

    @Test fun theNameOfAPropertyIsLevelWithAValueBesideAButton() {
        tap("メニュー")
        tap("ワークスペースを追加")
        name("t9xw4d")
        tap("space:" + m.shell.rows("workspaces").single { it.text("name") == "t9xw4d" }.text("id"))
        writeATask(CAT)
        tap("quick-submit")
        ui.onAllNodesWithText(CAT, useUnmergedTree = true).onFirst().performClick()
        ready()
        val before = Look.system
        try {
            for (system in listOf(1f, 2f)) {
                on { Look.system = system }
                ready()
                ui.onNodeWithTag("move").performScrollTo()
                val value = baselines("移動").single()
                val nearest = baselines("ワークスペース").minOf { abs(it - value) }
                assertTrue("$system $nearest", nearest <= ui.density.density * 2)
            }
        } finally { on { Look.system = before } }
    }

    @Test fun theNameOfARowIsLevelWithATallerValue() {
        ui.runOnUiThread {
            ui.activity.setContent {
                Lined("吾輩は") { Box(Modifier.height(48.dp), contentAlignment = Alignment.CenterStart) { Txt("猫である") } }
            }
        }
        val before = Look.system
        try {
            for (system in listOf(1f, 2f)) {
                on { Look.system = system }
                ui.waitForIdle()
                val apart = abs(baselines("吾輩は").single() - baselines("猫である").single())
                assertTrue("$system $apart", apart <= ui.density.density * 2)
            }
        } finally { on { Look.system = before } }
    }

    private fun baselines(text: String) = ui.onAllNodesWithText(text, useUnmergedTree = true).fetchSemanticsNodes().map { node ->
        val laid = mutableListOf<TextLayoutResult>()
        node.config[SemanticsActions.GetTextLayoutResult].action?.invoke(laid)
        node.positionInRoot.y + laid.single().firstBaseline
    }

    @Test fun lettersFollowThePhoneWhileGapsStopAtTheRoomTheyHave() {
        val before = Look.system
        try {
            Look.system = 1f
            val rem = Look.rem
            val sizes = listOf(1.3f, 1.4f, 2f, 3.1f).map { system ->
                Look.system = system
                Triple(Look.big, Look.rem / rem, Look.letters(Size.SM) / (Size.SM * rem))
            }
            assertEquals(listOf(false, true, true, true), sizes.map { it.first })
            for (size in sizes) assertEquals(1.3f, size.second, .001f)
            for ((system, size) in listOf(1.3f, 1.4f, 2f, 3.1f).zip(sizes)) assertEquals(system, size.third, .001f)
            assertTrue(Look.letters(Size.XL) / Look.letters(Size.SM) < Size.XL / Size.SM)
            for (system in listOf(1f, 1.3f, 3.1f)) {
                Look.system = system
                assertTrue(badgeHeight(small = false, snug = false) >= letters(.75f) * 1.25f)
                assertEquals(rem(1.125f), badgeHeight(small = true, snug = true))
            }
        } finally { Look.system = before }
    }

    @Test fun moreContrastDarkensTheLinesAndThePaleLetters() {
        until { Look.ready }
        for (dark in listOf(false, true)) {
            val tokens = Look.data.getJSONObject(if (dark) "dark" else "light")
            val (plain, half, full) = listOf(0f, .5f, 1f).map { Palette(tokens, dark, it) }
            fun apart(palette: Palette, color: Color): Float {
                val (low, high) = listOf(palette.background.luminance(), color.compositeOver(palette.background).luminance()).sorted()
                return (high + .05f) / (low + .05f)
            }
            for (of in listOf(Palette::border, Palette::input, Palette::rowBorder, Palette::mutedText, Palette::faint)) {
                assertTrue(apart(plain, of(plain)) < apart(half, of(half)))
                assertTrue(apart(half, of(half)) < apart(full, of(full)))
            }
            assertTrue(apart(full, full.mutedText) >= 7f)
            assertTrue(apart(full, full.border) >= 3f)
            assertEquals(plain.foreground, full.foreground)
        }
    }

    @Test fun talkBackHearsWhatIsOnWhatIsOpenAndWhatIsATitle() {
        on { window.go(Place()) }
        await("due-mine")
        ui.onNodeWithTag("title", true).assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
        ui.onNodeWithTag("due-mine").assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Checkbox)).assertIsOff()
        tap("due-mine")
        ui.onNodeWithTag("due-mine").assertIsOn()
        val bot = mainBot()
        on { settings("AiBots") }
        reach("bot-row:$bot")
        fun told(state: String) = ui.onNodeWithTag("bot-row:$bot").assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, state))
        told(tr("閉じている"))
        tap("bot-row:$bot")
        told(tr("開いている"))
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
        val colors = Look.colors
        tap("app-icon")
        tap("app-icon:star")
        ui.onNodeWithTag("app-icon:star").assertIsSelected()
        ui.waitUntil(WAIT) { worn() == listOf("home_star_standard") }
        capture("app-icon")
        tap("color:teal")
        ui.waitUntil(WAIT) { worn() == listOf("home_star_teal") }
        tap("app-icon:")
        ui.waitUntil(WAIT) { worn() == listOf("Home") }
        assertSame("the page is not drawn again for the icon of the app", colors, Look.colors)
    }

    @Test fun iconsPastTheFirstOnesAppearWhenScrolledAndArePicked() {
        val names = ask(screen("glyphs", "q" to "", "category" to null, "limit" to 240)).strings("icons")
        var picked = ""
        on { iconDialog("k6cs3n", "", "") { icon, _ -> picked = icon } }
        for (at in listOf(119, 200)) {
            await("icons")
            until { runCatching { ui.onNodeWithTag("icons").performScrollToNode(hasTestTag("icon:${names[at]}")) }.isSuccess }
            tap("icon:${names[at]}")
            assertEquals(names[at], picked)
            ui.onNodeWithTag("icon:${names[at]}").assertIsSelected()
        }
    }

    @Test fun aBotOpensAndClosesInTheSettings() {
        val bot = mainBot()
        on { settings("AiBots") }
        tap("bot-row:$bot")
        until { shown("bot-instructions") && shown("bot-name-input") }
        reach("bot-row:$bot").performTouchInput { click(centerLeft + Offset(19.dp.toPx(), 0f)) }
        until { !shown("bot-instructions") && !shown("bot-name-input") }
    }

    @Test fun theIconAndTheColorOfABotAreMarkedAndSavedWhenPicked() {
        val bot = mainBot()
        fun saved() = ask(screen("bot", "id" to bot)).let { it.text("icon") to it.text("color") }
        on { settings("AiBots", bot) }
        tap("bot-icon")
        ui.onNodeWithTag("color:標準").assertIsSelected()
        tap("icon:folder")
        ui.onNodeWithTag("icon:folder").assertIsSelected()
        until { saved() == "folder" to "" }
        tap("icon:briefcase")
        ui.onNodeWithTag("icon:briefcase").assertIsSelected()
        ui.onNodeWithTag("icon:folder").assertIsNotSelected()
        tap("color:teal")
        ui.onNodeWithTag("color:teal").assertIsSelected()
        ui.onNodeWithTag("color:標準").assertIsNotSelected()
        until { saved() == "briefcase" to "teal" }
        tap("color:標準")
        ui.onNodeWithTag("color:標準").assertIsSelected()
        until { saved() == "briefcase" to "" }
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
        writeATask(CAT)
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
        ui.onNodeWithTag("window-place:1", true).assertTextContains("すべてのタスク　吾輩")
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

    @Test fun theBackSwipeFollowsTheFingerAndLands() {
        on { window.go(Place("timer")) }
        moving {
            feels("back swipe starts", "beside") { ui.onRoot().performTouchInput { down(center); moveBy(Offset(80.dp.toPx(), 0f)) } }
            feels("back swipe follows", "beside") { ui.onRoot().performTouchInput { moveBy(Offset(60.dp.toPx(), 0f)) } }
            feels("back swipe lands", "beside", 200) { ui.onRoot().performTouchInput { up() } }
        }
        until { m.window.place.kind == "home" }
    }

    @Test fun theSheetOfATaskOpensAndClosesInTime() {
        val id = write("q7xk2mvp")
        moving {
            feels("sheet opens", "task-layer", 200) { ui.runOnUiThread { m.window.task = id } }
            await("detail-close")
            ready()
            feels("sheet closes", "task-layer", 150) { ui.onNodeWithTag("detail-close").performClick() }
        }
    }

    @Test fun theChatScrollsWithTheFinger() {
        answering("react")
        val bot = mainBot()
        on { openChat(bot) }
        await("message")
        for (text in listOf("q7xk2m", "k92cvb")) say(bot, List(24) { text }.joinToString("\n"))
        ready()
        moving {
            feels("chat scroll starts", "said-me") { ui.onNodeWithTag("history").performTouchInput { down(center); moveBy(Offset(0f, 80.dp.toPx())) } }
            feels("chat scroll follows", "said-me") { ui.onNodeWithTag("history").performTouchInput { moveBy(Offset(0f, 40.dp.toPx())) } }
            ui.onNodeWithTag("history").performTouchInput { up() }
        }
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

    @Test fun onlyTheModelAndTheUsageAreBelowTheMessage() {
        answering("cat")
        val bot = mainBot()
        on { openChat(bot) }
        ui.onNodeWithTag("model").assertIsDisplayed()
        ui.onNodeWithTag("service").assertDoesNotExist()
        ui.onNodeWithTag("effort").assertDoesNotExist()
        ui.onNodeWithTag("allow").assertDoesNotExist()
        ui.onNodeWithTag("pc").assertDoesNotExist()
        say(bot, NAMELESS)
    }

    private fun chatOf(bot: String): Talk {
        on { openChat(bot) }
        val talk = m.talk(bot)
        until { talk.form != null }
        return talk
    }

    private fun thinking(): Talk {
        ready()
        stage("hold")
        answering("hold")
        val talk = chatOf(mainBot())
        type("message", CAT)
        tap("送信")
        until { talk.writing == "名前は" }
        return talk
    }

    private fun finish(talk: Talk) {
        stage("go")
        until { !talk.running }
        assertEquals("", talk.fault)
    }

    private fun waitWith(talk: Talk, text: String) {
        type("message", text)
        await("送信")
        assertFalse(shown("停止"))
        tap("送信")
        await("停止")
        until { talk.rows.any { it.text("text") == text && it.optJSONObject("wait")?.rows("acts").orEmpty().isNotEmpty() } && talk.later.isEmpty() }
    }

    private fun asked(talk: Talk) = talk.history.filter { it.text("kind") == "me" }.map { it.text("text") }

    @Test fun messagesSentWhileTheBotThinksJoinItsAnswer() {
        val talk = thinking()
        assertTrue(shown("停止") && !shown("送信"))
        for (text in listOf("どこで生れたか", "見当がつかぬ")) waitWith(talk, text)
        assertEquals("", talk.fault)
        capture("chat-waiting")
        finish(talk)
        assertTrue(talk.later.isEmpty() && talk.rows.isEmpty())
        assertEquals(listOf(CAT, "どこで生れたか", "見当がつかぬ"), asked(talk))
        capture("chat-joined")
    }

    @Test fun aWaitingMessageIsCancelled() {
        val talk = thinking()
        for (text in listOf("どこで生れたか", "見当がつかぬ")) waitWith(talk, text)
        val last = talk.rows.last { it.text("kind") == "me" }
        on { talk.waiting(last, "cancel") }
        until { talk.rows.none { it.text("text") == "見当がつかぬ" } }
        finish(talk)
        assertEquals(listOf(CAT, "どこで生れたか"), asked(talk))
    }

    @Test fun aWaitingMessageIsSentNow() {
        val talk = thinking()
        waitWith(talk, "どこで生れたか")
        tap("waiting-now")
        until { talk.rows.any { it.text("text") == "どこで生れたか" && it.optJSONObject("wait") == null } && talk.running }
        until { talk.rows.last().text("kind") == "bot" }
        capture("chat-sent-now")
        finish(talk)
        assertEquals(listOf(CAT, "どこで生れたか"), asked(talk))
        assertTrue(talk.history.none { it.text("kind") == "note" && it.text("text").startsWith("中止しました") })
    }

    @Test fun aStoppedAnswerIsAskedAgainWithoutRepeatingTheQuestion() {
        val talk = thinking()
        tap("停止")
        until { !talk.running && talk.history.lastOrNull()?.optBoolean("again") == true }
        stage("go")
        tap("again")
        until { !talk.running && talk.history.none { it.optBoolean("again") } }
        assertEquals("", talk.fault)
        assertEquals(listOf(CAT), asked(talk))
    }

    @Test fun aBotGoesOnThinkingWhileAnotherChatIsOpen() {
        val talk = thinking()
        val bot = talk.bot
        tap("新しいチャット")
        until { m.talk(bot) !== talk && m.talk(bot).form != null }
        assertTrue(talk.running)
        on { openChat(bot, talk.id) }
        assertSame(talk, m.talk(bot))
        waitWith(talk, "見当がつかぬ")
        finish(talk)
        assertEquals(listOf(CAT, "見当がつかぬ"), asked(talk))
    }

    private fun written(name: String, write: (java.io.OutputStream) -> Unit): Uri {
        val file = File(ui.activity.cacheDir, name)
        file.outputStream().use(write)
        return Uri.fromFile(file)
    }

    private fun aPicture() = written("q7xk2m.png") { out ->
        val image = Bitmap.createBitmap(320, 200, Bitmap.Config.ARGB_8888)
        image.eraseColor(0xFF2A7F8E.toInt())
        image.compress(Bitmap.CompressFormat.PNG, 100, out)
    }

    private fun aText() = written("w8dk3r.txt") { it.write("名前はまだ無い。".toByteArray()) }

    private fun attach(talk: Talk, vararg files: Uri) {
        on { talk.attach(files.toList()) }
        until { talk.files.size == files.size && talk.files.all { it.part != null } }
    }

    @Test fun thePlacesToAttachFromAreShown() {
        chatOf(mainBot())
        tap("ファイルを添付")
        await("menu:写真")
        capture("attach-menu")
        ui.onNodeWithTag("menu:ファイル").assertExists()
    }

    @Test fun anAttachedFileIsTakenOff() {
        val talk = chatOf(mainBot())
        attach(talk, aPicture(), aText(), written("p4r7wd.txt") { it.write("とんと見当がつかぬ".toByteArray()) })
        ui.onAllNodesWithTag("ファイルを外す").onLast().performClick()
        until { talk.files.size == 2 }
        assertEquals(listOf("q7xk2m.png", "w8dk3r.txt"), talk.files.map { it.name })
        await("file:q7xk2m.png")
        capture("attached")
    }

    @Test fun attachedFilesStayWithTheirChat() {
        answering("cat")
        val bot = mainBot()
        val talk = chatOf(bot)
        say(bot, CAT)
        val kept = talk.id
        attach(talk, aText())
        on { startChat(bot) }
        until { talk.form != null && talk.id != kept }
        assertTrue(talk.files.isEmpty())
        attach(talk, aPicture(), aText())
        on { openChat(bot, kept) }
        until { talk.form != null && talk.id == kept }
        assertEquals("w8dk3r.txt", talk.files.single().name)
        on { talk.drop(talk.files.single()) }
        on { startChat(bot) }
        until { talk.form != null && talk.id != kept }
        assertEquals(2, talk.files.size)
    }

    @Test fun picturesAndFilesAreSentWithAMessage() {
        answering("cat")
        val bot = mainBot()
        val talk = chatOf(bot)
        attach(talk, aPicture(), aText())
        say(bot, CAT)
        assertTrue(talk.files.isEmpty())
        await("file:w8dk3r.txt")
        val row = talk.history.first { it.text("kind") == "files" }
        assertEquals(listOf("q7xk2m.png", "w8dk3r.txt"), row.rows("rows").map { it.text("name") })
        capture("attached-sent")
    }

    @Test fun aFileSentWhileTheBotThinksWaitsWithItsMessage() {
        change("theme", "value" to "dark")
        val talk = thinking()
        attach(talk, aText())
        tap("送信")
        until { talk.rows.any { it.rows("files").isNotEmpty() } }
        capture("attached-waiting-dark")
        finish(talk)
        assertEquals(1, talk.history.count { it.text("kind") == "files" })
    }

    @Test fun anotherRequestSentWhileTheBotThinksIsAnsweredInItsOwnThread() {
        val talk = thinking()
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
        val bot = mainBot()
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
        val bot = mainBot()
        on { openChat(bot) }
        say(bot, NAMELESS)
        ui.onAllNodesWithTag("said-bot").onFirst().performTouchInput { longClick(centerLeft + Offset(3.dp.toPx(), 0f)) }
        tap("menu:一部を選択")
        await("selectable")
        ui.onNode(hasText(CAT) and hasAnyAncestor(hasTestTag("selectable")), true).assertIsDisplayed()
        capture("select")
        on { layers.clear() }
    }

    @Test fun aBotOffersChoicesAndMovesTheScreen() {
        answering("offer")
        val bot = mainBot()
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
        val bot = mainBot()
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
        val bot = mainBot()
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
        val bot = mainBot()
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
        val bot = mainBot()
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
        val bot = mainBot()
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
        val bot = mainBot()
        on { openChat(bot) }
        say(bot, CAT)
        val talk = m.talk(bot)
        fun said(kind: String) = talk.history.filter { it.text("kind") == kind }
        await("reaction:👍")
        assertEquals(1, said("me").size)
        assertEquals(0, said("bot").size)
        capture("reaction")
        answering("cat")
        ui.onAllNodesWithTag("said-me").onFirst().performTouchInput { longClick(centerRight - Offset(3.dp.toPx(), 0f)) }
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
        ui.onAllNodesWithTag("said-bot").onFirst().performTouchInput { longClick(centerLeft + Offset(3.dp.toPx(), 0f)) }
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
        val bot = mainBot()
        on { openChat(bot) }
        openServices()
        val (group, rows) = services().groupBy { it.text("group") }.entries.first { (name, rows) -> rows.none { name in it.text("name") } }
        type("pick-search", group)
        for (row in rows) await("service:${row.text("id")}")
        capture("service-group")
    }

    @Test fun theListOfServicesFillsAfterItsFirstRows() {
        val rows = List(20) { json("id" to "${"q7xk2mvp9rtc4wzn8hbd"[it]}${"m3vd8wpa5kfj7ytg2sxe"[it]}4z${"t4hz9wk2nc6rb8qv3jfp"[it]}") }
        val families = listOf(Family("q7xk2m", rows.take(9), false), Family("v4tn8c", rows.drop(9), true))
        assertEquals(rows.take(16), Family.front(families, 16).flatMap { it.rows })
        assertEquals(listOf("q7xk2m"), Family.front(families, 9).map { it.name })
        assertEquals(listOf("q7xk2m", "v4tn8c"), Family.front(families, 10).map { it.name })
        val bot = mainBot()
        on { openChat(bot) }
        openServices()
        for (row in services()) await("service:${row.text("id")}")
    }

    @Test fun theChosenLanguageIsKept() {
        val before = Words.chosen
        for (code in listOf("ja", "", "en")) {
            on {
                Words.choose(app, code)
                Words.load(app)
            }
            assertEquals(code, Words.chosen)
        }
        on { settings("AiModel") }
        await("setting:AiService")
        assertEquals("en", Words.chosen)
        on { settings("Language") }
        tap("choice:Language:ja")
        assertEquals("ja", Words.chosen)
        assertFalse(Words.grown)
        on { Words.choose(app, before) }
    }

    @Test fun theSizeOfTheButtonsIsKeptOnThePhone() {
        on { settings("Display") }
        val saved = m.base.obj("settings").toString()
        for (size in listOf(160, 100)) {
            tap("choice:ButtonSize:$size")
            on { Buttons.load(app) }
            assertEquals(size, Buttons.chosen)
            assertEquals(size / 100f, Look.grip)
        }
        assertEquals(saved, m.base.obj("settings").toString())
        tap("choice:ButtonSize:120")
        assertFalse(prefs.contains("buttons"))
        on { resize(140) }
        on { layers.clear() }
        assertEquals(140, Buttons.chosen)
        on { settings("Display") }
        reach("choice:ButtonSize:140")
        on { layers.clear() }
        on { Buttons.load(app) }
        assertEquals(140, Buttons.chosen)
    }

    @Test fun theButtonsAboveAChatShrinkToFitANarrowPhone() {
        for ((room, orbs) in listOf(337.dp to 4, 337.dp to 3, 600.dp to 4)) {
            val orb = orbThatFits(room, orbs, 73.dp, 64.dp)
            assertTrue("$orb in $room", orb >= TOUCH && (orb + u(4)) * orbs + 73.dp <= room)
            assertEquals("$orb in $room", room == 600.dp || orbs == 3, orb == 64.dp)
        }
    }

    @Test fun contrastAndReducedMotionFollowThePhone() {
        fun phone(command: String) = ParcelFileDescriptor.AutoCloseInputStream(runner.uiAutomation.executeShellCommand(command)).use { it.readBytes().decodeToString().trim() }
        val names = listOf("global animator_duration_scale", "secure contrast_level")
        val before = names.map { phone("settings get $it") }
        fun set(name: String, value: String) = phone(if (value == "null") "settings delete $name" else "settings put $name $value")
        val (speed, contrast) = names
        try {
            on { Look.still = false }
            set(speed, "1")
            set(contrast, "0")
            until { !Look.still }
            ui.waitForIdle()
            val plain = C.border
            set(speed, "0")
            set(contrast, "1")
            until { Look.still && C.border != plain }
            val strong = C.border
            runner.runOnMainSync { Look.follow(ui.activity)() }
            assertTrue(Look.still)
            assertEquals(strong, C.border)
            set(speed, "1")
            set(contrast, "0")
            until { !Look.still && C.border == plain }
        } finally {
            names.zip(before).forEach { (name, value) -> set(name, value) }
            runner.runOnMainSync { Look.still = true }
        }
    }

    @Test fun theStatsAndTheHistoryAreShownWholeInLargeText() {
        val task = write(CAT)
        change("status", "id" to task, "status" to "completed")
        on { Look.system = Look.ROOM; stats("all") }
        shownWhole("すべてのタスクの統計", "中央値", "予想内")
        on { layers.stack.toList().forEach { layers.close(it) }; history(task) }
        shownWhole("作成")
    }

    @Test fun thePeopleOfATaskAreShownWholeInLargeText() {
        val task = write(CAT)
        change("new_person", "id" to task)
        on { Look.system = Look.ROOM; window.task = task }
        reach("p-people")
        shownWhole("新規担当者")
    }

    @Test fun theWordsOfTheMenusAreShownWhole() {
        tap("app-menu")
        shownWhole("配色", "タブを追加", "bots", "通知", "プロファイル", "設定")
        on { layers.closeMenus(); headerMenu(androidx.compose.ui.geometry.Rect.Zero) }
        shownWhole("元に戻す", "やり直す", "新しいウィンドウ", "設定", "キー操作")
    }

    @Test fun theButtonsAreWideEnoughForAFingerInEverySize() {
        val bot = namedBot()
        change("put", "kind" to "settings", "id" to "", "key" to "AiAutoRun", "value" to true)
        on { openChat(bot) }
        reach("auto")
        val bars = listOf(
            listOf("メニュー", "app-menu"), listOf("会話の一覧", "bot-pill", "auto", "新しいチャット", "chat-menu"), listOf("ファイルを添付", "送信"),
        )
        var small = 0f
        for (size in listOf(100, 120, 140, 160)) {
            on { resize(size) }
            ui.waitForIdle()
            for (bar in bars) {
                val nodes = bar.map { ui.onNodeWithTag(it).fetchSemanticsNode() }
                for ((tag, node) in bar.zip(nodes)) with(ui.density) { assertTrue("$tag at $size: ${node.size}", node.size.width.toDp() >= 47.5.dp && node.size.height.toDp() >= 47.5.dp) }
                nodes.zipWithNext { left, right -> assertTrue("$bar at $size", left.positionInRoot.x + left.size.width <= right.positionInRoot.x) }
            }
            ui.onNodeWithTag("app-menu").assertIsDisplayed()
            val (menu, more) = listOf("メニュー", "app-menu").map { ui.onNodeWithTag(it).fetchSemanticsNode() }
            assertTrue("one row at $size", menu.positionInRoot.y < more.positionInRoot.y + more.size.height && more.positionInRoot.y < menu.positionInRoot.y + menu.size.height)
            val orb = ui.onNodeWithTag("送信").fetchSemanticsNode().size.width.toFloat()
            assertTrue("$small, then $orb at $size", orb >= small)
            small = orb
        }
        tap("配色")
        await("menu:ダーク")
    }

    @Test fun theSettingsAndTheSetupOfAChatFitInLargeLetters() {
        val bot = namedBot()
        val before = Look.system
        try {
            on { Look.system = 1.3f }
            on { openChat(bot) }
            await("service-setup")
            ui.onNodeWithTag("service-setup").performScrollTo().assertIsDisplayed()
            on { settings("AiBots") }
            await("bot-row:$bot")
            shownWhole("h6zm9r", "設定を検索")
        } finally { on { Look.system = before } }
    }

    @Test fun settingsStartAtTheAskedSection() {
        on { settings("AiModel") }
        await("setting:AiService")
        ui.onNodeWithTag("setting:AiService").assertIsDisplayed()
        type("設定を検索", "q7xk2mvp")
        until { ui.onAllNodesWithText("見つかりません。").fetchSemanticsNodes().isNotEmpty() }
        type("設定を検索", "")
        await("setting:AiService")
    }

    @Test fun iconsAreDrawnBeforeTheScreenThatShowsThem() {
        assertTrue(Art.has("search") && Art.has("star-filled"))
        var made = ""
        on { run {
            made = send(edit("new_workspace")).text("id")
            send(edit("workspace_icon", "id" to made, "icon" to "squirrel", "color" to null))
            load()
        } }
        until { m.shell.rows("workspaces").any { it.text("icon") == "squirrel" } }
        assertTrue(Art.has("squirrel"))
        on { run {
            send(edit("delete_workspace", "id" to made))
            load()
        } }
        until { m.shell.rows("workspaces").none { it.text("id") == made } }
    }

    @Test fun aServiceWithoutAKeyIsListedLastAndOpensItsSettings() {
        val bot = mainBot()
        on { openChat(bot) }
        val last = m.shelved(services()).last()
        assertTrue(last.unset && last.rows.any { it.text("id") == "gemini" })
        val kept = Seat(m).served().id to m.talk(bot).seat.served().id
        openServices()
        type("pick-search", "Gemini")
        tap("service:gemini")
        until { m.fitting == "gemini" && shown("dialog-close") && shown("key") }
        assertEquals(kept, Seat(m).served().id to m.talk(bot).seat.served().id)
        capture("service-unset")
        on { layers.clear() }
        on { settings("AiBots", bot) }
        tap("bot-service")
        type("pick-search", "Gemini")
        tap("service:gemini")
        until { m.fitting == "gemini" && shown("key") }
        assertEquals(kept, Seat(m).served().id to m.talk(bot).seat.served().id)
    }

    @Test fun savingTheKeyOfAnUnsetServiceKeepsTheStandardOne() {
        on { m.stand(null) }
        val kept = Seat(m).served().id
        on { settings("AiModel") }
        tap("service")
        tap("service:openai")
        until { m.fitting == "openai" && shown("key") }
        type("key", "h4q9xw")
        tap("key-save")
        until { !m.unset("openai") }
        assertEquals("" to kept, m.standard to Seat(m).served().id)
        tap("service")
        tap("service:openai")
        until { m.standard == "openai" && Seat(m).served().id == "openai" }
        on {
            m.dropKey(Seat(m).served())
            m.stand(null)
        }
    }

    @Test fun aKeyIsKeptBeforeAndAfterTheModelsFailToLoad() {
        val service = services().first { it.text("id") == "gemini" }
        val entered = Connection.make(service).copy(endpoint = "https://q7xk2mvp.example", token = "h4q9xw")
        fun reopened() = Connections(prefs).option(mine, "gemini", m.services())
        assertEquals("", entered.model)
        on {
            keep(service, entered)
            assertEquals(entered, reopened())
        }
        until { m.listed(entered)?.fault.orEmpty().isNotEmpty() }
        assertEquals(entered, reopened())
        on { addProfile() }
        on { selectProfile(mine) }
        assertEquals(entered, m.connection(service))
        assertFalse(m.unset("gemini"))
        on { dropKey(Seat(this) { "gemini" }.served()) }
        assertEquals("", reopened()?.token)
        assertTrue(m.unset("gemini"))
    }

    @Test fun updatesShowTheVersionAndTheSwitchIsKept() {
        open("Update", "app-version")
        ui.onNodeWithTag("app-version", true).assertTextEquals(app.packageManager.getPackageInfo(app.packageName, 0).versionName!!)
        tap("switch:AutoUpdate")
        until { m.base.obj("jobs").optBoolean("refresh") }
        ui.onNodeWithTag("switch:AutoUpdate").assertIsOn()
        ui.onNodeWithTag("switch:AutoUpdate").assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Switch))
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
        val before = Seat(m) { m.fitting }.served().model
        tap("model")
        type("pick-search", "q8y3pv")
        ui.onNodeWithTag("model:typed").assertDoesNotExist()
        ui.onNodeWithText("見つかりません").assertExists()
        assertEquals(before, Seat(m) { m.fitting }.served().model)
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
        until { Seat(m) { m.fitting }.served().own.endpoint == "http://w8r3kd.example:1234" }
    }

    @Test fun aThemeIsSavedAndRemoved() {
        open("Theme", "theme-save")
        tap("theme-save")
        name("f8x2kw")
        val saved = setting("Themes").rows("choices").single { it.optBoolean("own") }
        assertEquals("f8x2kw", saved.text("name"))
        tap("theme-remove:${saved.text("id")}")
        tap("confirm")
        assertTrue(setting("Themes").rows("choices").none { it.optBoolean("own") })
    }

    @Test fun rowsOfTheListAreApartOnlyAsCards() {
        val ids = listOf(write("q7xk2mvp"), write("b3nf6yhc"))
        for (on in listOf("false", "true")) {
            change("put", "kind" to "settings", "id" to "", "key" to "Cards", "value" to on)
            ui.runOnIdle { m.window.go(Place("list", "all")) }
            until { ids.all { shown("task:$it") } && Look.cards == (on == "true") }
            ui.waitForIdle()
            val (first, second) = ids.map { ui.onNodeWithTag("task:$it").fetchSemanticsNode().boundsInRoot }.sortedBy { it.top }
            val room = second.top - first.bottom
            assertTrue("room between rows with cards $on: $room", if (on == "true") room > 3 * ui.density.density else room < 3 * ui.density.density)
            ui.onNodeWithTag("filter:sort").assertIsDisplayed()
            ui.onNodeWithTag("list-search").assertIsDisplayed()
        }
    }

    @Test fun theTextZoomMovesToTheNextStep() {
        open("Display", "縮小")
        for ((button, size) in listOf("縮小" to "110", "拡大" to "125")) {
            change("put", "kind" to "settings", "id" to "", "key" to "TextZoom", "value" to "115")
            tap(button)
            until { setting("TextZoom").text("value") == size }
        }
    }

    @Test fun theTextZoomIsKeptAfterTheScreenIsMadeAgain() {
        on { settings("Appearance") }
        change("put", "kind" to "settings", "id" to "", "key" to "TextZoom", "value" to "126")
        ui.activityRule.scenario.recreate()
        ready()
        assertEquals("126", setting("TextZoom").text("value"))
        capture("zoom")
    }

    @Test fun theTabsOfTheListStayInOneRowWithLargerText() {
        change("put", "kind" to "settings", "id" to "", "key" to "TextZoom", "value" to "125")
        on { window.go(Place("list", "all")) }
        until { shown("list-tab:open") }
        val tabs = ui.onAllNodes(SemanticsMatcher("tab of the list") { it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith("list-tab:") == true }).fetchSemanticsNodes()
        assertTrue(tabs.size > 1)
        assertEquals(1, tabs.map { it.boundsInRoot.top.toInt() }.toSet().size)
    }

    private fun open(section: String, tag: String) {
        on { settings(section) }
        await("settings")
        ui.mainClock.advanceTimeBy(3_000)
        ready()
        if (!shown(tag)) ui.onNodeWithTag("settings").performScrollToNode(hasTestTag(tag))
        ui.onAllNodesWithTag(tag).onFirst().performScrollTo()
        ready()
    }

    private fun turnTo(section: String) {
        ui.onNodeWithTag("settings").performScrollToKey("card:$section")
        ready()
    }

    @Test fun aKeyThatIsNotSavedStaysWhileTheSettingsScroll() {
        open("AiModel", "service")
        tap("service")
        tap("service:openai")
        until { !shown("service:openai") }
        type("key", "h4q9xw")
        ui.runOnIdle { ui.activity.window.decorView.findFocus()?.clearFocus() }
        turnTo("Plugins")
        until { !shown("key") }
        turnTo("AiModel")
        tap("key-save")
        until { shown("key-state") }
        assertEquals("h4q9xw", m.connections.option(m.profile, "openai", m.services())?.token)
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
    }

    @Test fun twoPressesIssueOneAccessKey() {
        open("AccessKeys", "key-add")
        val press = ui.onNodeWithTag("key-add").fetchSemanticsNode().config[SemanticsActions.OnClick].action!!
        on {
            press()
            press()
        }
        until { shown("key-name-input") }
        assertEquals(1, ask(native("access", "command" to "list")).rows("keys").size)
    }

    @Test fun aRuleWithoutAKeyIsAddedAndRemoved() {
        fun kept(kind: String) = ask(native("access", "command" to "list")).rows(kind)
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

    private fun calDavCalendars() = ask(native("caldav", "command" to "list")).rows("accounts").flatMap { it.rows("calendars") }.associateBy { it.text("name") }

    private fun connectCalDav(): String {
        fun place(name: String, read: Boolean) = json("href" to "/$name/", "name" to name, "read" to read)
        val found = json(
            "base" to "https://az5pk3.example/dav/", "user" to "h4n8wq", "addresses" to emptyList<String>(),
            "calendars" to listOf(place("c7ge82", false), place("k3vw9r", true)),
        )
        val account = ask(native("caldav", "command" to "add", "values" to json("found" to "$found", "chosen" to "[\"/c7ge82/\"]", "name" to "t8mz4q"))).text("added")
        on { refresh() }
        return account
    }

    private fun marked(space: String, told: String) =
        ui.onAllNodes(hasTestTag("space-sync:$space") and hasContentDescription(told, substring = true)).fetchSemanticsNodes().isNotEmpty()

    @Test fun onlyAConnectedCalendarHasAMarkedWorkspace() {
        connectCalDav()
        val own = calDavCalendars().getValue("c7ge82").text("workspace")
        assertTrue(own.isNotEmpty())
        assertTrue(calDavCalendars().getValue("k3vw9r").isNull("workspace"))
        tap("メニュー")
        until { marked(own, "オンライン") }
        assertEquals(1, ui.onAllNodes(SemanticsMatcher("sync of a workspace") { it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith("space-sync:") == true }).fetchSemanticsNodes().size)
        capture("space-sync")
    }

    @Test fun aConnectedCalendarGoesBackToItsWorkspace() {
        connectCalDav()
        val (id, own) = calDavCalendars().getValue("c7ge82").let { it.text("id") to it.text("workspace") }
        open("Sync", "caldav")
        tap("caldav-on:$id")
        assertTrue(calDavCalendars().getValue("c7ge82").isNull("workspace"))
        assertFalse(shown("caldav-link:$id"))
        tap("caldav-on:$id")
        assertEquals(own, calDavCalendars().getValue("c7ge82").text("workspace"))
        capture("caldav")
    }

    @Test fun aFailedSyncIsMarkedUntilTheNextOneSucceeds() {
        val account = connectCalDav()
        val own = calDavCalendars().getValue("c7ge82").text("workspace")
        val failed = "パスワードかトークンを入力し直してください"
        tap("メニュー")
        until { marked(own, "オンライン") }
        tap("space-sync:$own")
        until { marked(own, failed) }
        capture("space-sync-fault")
        tap("space-sync:$own")
        until { marked(own, failed) }
        fun heard(before: JSONObject, now: JSONObject) = on { accounts.hears(json(account to before), json(account to now)) }
        val healthy = json("syncing" to false)
        heard(healthy, healthy)
        heard(healthy, json("syncing" to true))
        assertTrue(marked(own, failed))
        heard(json("syncing" to true), healthy)
        until { marked(own, "オンライン") }
    }

    @Test fun aConnectedCalendarMovesToANewWorkspace() {
        connectCalDav()
        val (id, own) = calDavCalendars().getValue("c7ge82").let { it.text("id") to it.text("workspace") }
        open("Sync", "caldav")
        tap("caldav-link:$id")
        tap("menu:新しいワークスペース")
        assertFalse(calDavCalendars().getValue("c7ge82").text("workspace") in setOf("", own))
    }

    @Test fun aCalDavAccountIsRemovedWithItsCalendars() {
        val account = connectCalDav()
        open("Sync", "caldav")
        tap("caldav-remove:$account")
        tap("confirm")
        assertTrue(calDavCalendars().isEmpty())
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

    @Test fun theShownPageOfAnArtifactIsSavedAsOneFile() {
        val id = ask(edit("new_artifact", "task" to null, "kind" to "markdown", "body" to CAT)).text("id")
        on { window.go(Place("artifact", id)) }
        expectPage(CAT)
        val script = ask(json("snapshot" to "script"))
        told(script.text("start"))
        until { ask(json("snapshot" to "look", "answer" to told(script.text("poll")), "title" to CAT)).getBoolean("ready") }
        val file = File(m.cache, "q7xk2mvp.html")
        ask(json("snapshot" to "write", "answer" to told(script.text("poll")), "title" to CAT, "path" to file.absolutePath))
        assertTrue(CAT in file.readText())
        file.delete()
    }

    @Test fun escapeAsksBeforeAWrittenPageIsLeft() {
        val id = ask(edit("new_artifact", "task" to null, "kind" to "markdown", "body" to CAT)).text("id")
        on { window.go(Place("artifact", id)) }
        expectPage(CAT)
        tap("edit-artifact")
        val text = "document.getElementById('page')?.contentDocument?.querySelector('[data-md]')"
        until { told("location.pathname") == "\"/.edit/\"" && told("!!$text?.closest('[contenteditable=true]')") == "true" }
        told("{ const at = $text; at.textContent = 't8mz4q'; at.dispatchEvent(new Event('input', { bubbles: true })) } ''")
        until { "t8mz4q" in m.drafts["direct:$id"] }
        fun press(key: String) =
            told("(document.activeElement.contentDocument?.body ?? document.activeElement).dispatchEvent(new KeyboardEvent('keydown', { key: '$key', bubbles: true, cancelable: true, view: document.activeElement.contentWindow ?? window })); ''")
        press("Escape")
        assertEquals("true", told("document.getElementById('ask').open"))
        press("Escape")
        assertEquals("false", told("document.getElementById('ask').open"))
        assertTrue("t8mz4q" in told("$text.textContent"))
        press("Escape")
        press("Enter")
        expectPage(CAT)
        assertTrue(CAT in ask(native("edit", "kind" to "artifact", "id" to id)).obj("values").text("body"))
    }

    private fun openAPage(): String {
        val id = ask(edit("new_artifact", "task" to null, "kind" to "markdown", "body" to CAT)).text("id")
        on { window.go(Place("artifact", id)) }
        await("artifact-page")
        return id
    }

    private fun answersOf(id: String, url: String): Pair<List<String>, (Int) -> Unit> {
        val answers = mutableListOf<String>()
        return answers to { n ->
            on {
                val text = json("id" to n, "name" to "fetch", "args" to json("url" to url)).toString()
                run { traffic(id).hear(text) { answers += it } }
            }
        }
    }

    private fun refuse(id: String, origin: String) {
        val (answers, fetch) = answersOf(id, "$origin/w5hk8d")
        fetch(1)
        await("net-ask")
        tap("net-ask-deny")
        until { answers.size == 1 }
        tap("open-net")
    }

    @Test fun aPageIsRefusedWhereItIsNotAllowed() {
        val id = openAPage()
        val origin = "http://127.0.0.1:9"
        val (answers, fetch) = answersOf(id, "$origin/w5hk8d")
        fetch(1)
        await("net-ask")
        capture("net-ask")
        tap("net-ask-deny")
        until { answers.size == 1 }
        assertTrue("許可されていません" in answers.single())
        tap("open-net")
        assertEquals("拒否", m.traffic(id).log.single().text("state"))
    }

    @Test fun aPageSendsOnlyWhereItIsAllowed() {
        val id = openAPage()
        val server = ServerSocket(0)
        val serving = Thread {
            server.accept().use { line ->
                val heard = line.getInputStream().bufferedReader()
                while (!heard.readLine().isNullOrEmpty()) Unit
                line.getOutputStream().write("HTTP/1.1 200 OK\r\ncontent-length: 6\r\nconnection: close\r\n\r\nt8mz4q".toByteArray())
            }
        }.apply { start() }
        val origin = "http://127.0.0.1:${server.localPort}"
        refuse(id, origin)
        val (answers, fetch) = answersOf(id, "$origin/w5hk8d")
        tap("net-state:$origin")
        until { m.traffic(id).hosts.single().optBoolean("allowed") }
        fetch(2)
        until { answers.size == 1 }
        serving.join()
        server.close()
        assertTrue("\"status\":200" in answers.last())
    }

    @Test fun aCertificateIsSentToTheChosenPlace() {
        val id = openAPage()
        val origin = "http://127.0.0.1:9"
        refuse(id, origin)
        val p12 = File(m.cache, "n4rj9w.p12")
        p12.writeBytes(runner.context.assets.open("legacy.p12").use { it.readBytes() })
        on { run { traffic(id).add(android.net.Uri.fromFile(p12), "w8dz3nq7") } }
        until { m.traffic(id).certs.size == 1 }
        val cert = m.traffic(id).certs.single().text("id")
        assertEquals("w8dz3nq7", m.connections.secret("cert.${m.profile}.$cert"))
        tap("net-cert:$origin")
        tap("menu:n4rj9w.p12")
        until { m.traffic(id).hosts.single().text("cert") == cert }
        tap("net-sent:0")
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
        screenshot().getColor(page.center.x.toInt(), (page.bottom - 15 * ui.density.density).toInt()).luminance() < .5f == dark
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

    @Test fun aWebPageHearsOfPasskeysOnlyWithAProvider() {
        lateinit var browsing: Browsing
        ui.runOnUiThread {
            browsing = Browsing(app)
            browsing.web.loadDataWithBaseURL("https://q7xk2mvp.example/", "<title>m5zx82</title>", "text/html", "utf-8", null)
        }
        until { ui.runOnUiThread<Boolean> { browsing.web.title == "m5zx82" && browsing.web.progress == 100 } }
        val told = AtomicReference("")
        ui.runOnUiThread { browsing.web.evaluateJavascript("typeof PublicKeyCredential", told::set) }
        until { told.get().isNotEmpty() }
        assertEquals(if (passkeys(app)) "\"function\"" else "\"undefined\"", told.get())
        ui.runOnUiThread { browsing.web.destroy() }
    }

    @Test fun aLockedProfileShowsNothingUntilItIsUnlocked() {
        write(CAT)
        on { window.go(Place("list", "all")) }
        writeATask(NAMELESS)
        on {
            authentication = mine to true
            verified(true)
        }
        assertTrue(m.lockEnabled)
        ui.onAllNodesWithText(CAT).onFirst().assertExists()
        val greeting = m.greeting
        on { lock() }
        on { lock() }
        assertEquals(greeting + 1, m.greeting)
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
        assertNotNull(m.stillOpen())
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
        assertNull(m.stillOpen())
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
        val bot = mainBot()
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

    @Test fun twoPressesAddOneProfile() {
        val before = m.profiles.keys().asSequence().toSet()
        on {
            addProfile("c7wq2n")
            addProfile("c7wq2n")
        }
        until { m.profiles.text(m.profile) == "c7wq2n" && m.shell.length() > 0 }
        assertEquals(setOf(m.profile), m.profiles.keys().asSequence().toSet() - before)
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
            Place("bot", mainBot()) to "bot-page", Place("terminal") to "terminal-page", Place("timer") to "timer-page",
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

    @Test fun aSoundGoesOnAfterItsOperationIsDone() {
        ask(edit("clock_style", "owner" to "timer", "set" to json("sound" to "plugin:studio/bell")))
        ui.runOnUiThread { Chime.ring(m, json("owner" to "timer", "field" to "sound")) }
        until { Chime.players["timer"]?.isPlaying == true }
        ui.runOnUiThread {
            assertEquals(0, m.working)
            assertTrue(Chime.players.getValue("timer").isPlaying)
        }
    }

    private fun pressMusic(patience: Long, then: () -> Unit = {}) {
        on { window.go(Place("pomodoro")) }
        val press = reach("music-toggle").fetchSemanticsNode().config[SemanticsActions.OnClick].action!!
        val audio = app.getSystemService(AudioManager::class.java)
        until { !audio.isMusicActive }
        val usual = musicPatience
        musicPatience = patience
        ui.runOnUiThread {
            m.layers.hush()
            press()
            musicPatience = usual
            then()
        }
    }

    @Test fun aMusicButtonTellsThatNoMusicIsPlaying() {
        pressMusic(200)
        until { m.layers.notice?.text == "再生中の音楽がありません" }
    }

    @Test fun aMusicButtonThatStartsMusicTellsNothing() {
        val tone = ToneGenerator(AudioManager.STREAM_MUSIC, ToneGenerator.MIN_VOLUME)
        try {
            pressMusic(1_000) { assertTrue(tone.startTone(ToneGenerator.TONE_DTMF_0)) }
            SystemClock.sleep(1_200)
            ui.waitForIdle()
            assertNull(m.layers.notice)
        } finally {
            tone.release()
        }
    }

    @Test fun aTimerThatEndsOnAnotherPageLeavesItsNotice() {
        on { window.go(Place("timer")) }
        ask(native("clock", "command" to "duration", "task" to "0:02"))
        ask(native("clock", "command" to "start"))
        on { window.go(Place("home")) }
        on { run { load() } }
        until { ask(screen("notices")).rows("rows").any { it.text("text").contains("タイマー") } }
    }

    @Test fun aNoticeIsFlickedAwayByTheFinger() {
        ask(native("fault", "text" to CAT))
        val rows = { ask(screen("notices")).rows("rows") }
        val row = "notice:${rows().single().text("id")}"
        on { run { load() } }
        on { notices() }
        await(row)
        ready()
        ui.onNodeWithTag(row).performTouchInput { swipe(center, center - Offset(30.dp.toPx(), 0f), 1000) }
        ready()
        ui.onNodeWithTag(row).assertIsDisplayed()
        assertEquals(1, rows().size)
        ui.onNodeWithTag(row).performTouchInput { swipeLeft() }
        until { rows().isEmpty() }
        until { ui.onAllNodesWithTag(row).fetchSemanticsNodes().isEmpty() }
    }

    @Test fun aFailureFlickedAwayComesBackWhenItChanges() {
        val failed = { detail: String ->
            val failure = JSONObject().put("what", "q7xk2mvp").put("target", "m2vx8rjd").put("reason", "w9tz4bnc")
                .put("count", 1).put("detail", detail).put("place", "Sync")
            ask(native("fault", "text" to "q7xk2mvp", "failure" to failure))
        }
        failed("h5pk7qse")
        val rows = { ask(screen("notices")).rows("rows") }
        val row = "notice:${rows().single().text("id")}"
        on { run { load() } }
        on { notices() }
        await(row)
        ready()
        ui.onNodeWithTag(row).performTouchInput { swipeLeft() }
        until { rows().isEmpty() }
        until { ui.onAllNodesWithTag(row).fetchSemanticsNodes().isEmpty() }
        on { run { load() } }
        failed("r7kq2mvx")
        on { run { load() } }
        await(row)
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

    private fun standBeforeThePc() {
        stage("on")
        runner.uiAutomation.grantRuntimePermission(app.packageName, Manifest.permission.CAMERA)
        tap("プロファイル")
        capture("profile")
        tap("profile-sync")
        await("needs-lock")
        assertFalse(shown("scanner"))
        capture("pc-needs-lock")
        locks(true)
        await("scanner")
    }

    private fun beforeTheLanIsAllowed(work: () -> Unit): Int {
        val real = Main.usesLan
        var asked = 0
        Main.usesLan = {
            asked += 1
            false
        }
        try { work() } finally { Main.usesLan = real }
        return asked
    }

    @Test fun aPcIsAddedAfterTheLanIsAsked() {
        assertTrue(beforeTheLanIsAllowed(::standBeforeThePc) > 0)
    }

    @Test fun anAccountOnTheLanIsLookedForAfterTheLanIsAsked() {
        val asked = beforeTheLanIsAllowed {
            open("Sync", "caldav-add")
            tap("caldav-add")
            tap("caldav-pick:caldav")
            type("caldav-url", "q7xk2mvp.local")
            type("caldav-user", "t8mz4q")
            type("caldav-password", "h4q9xw")
            tap("caldav-connect")
            await("caldav-fault")
        }
        assertTrue(asked > 1)
    }

    private fun havePc() {
        stage("on")
        stage("reset")
        stage("edit")
        locks(true)
        ready()
        val asked = ask(pc("join", "code" to stage("code").text("code"), "name" to "q7xk2mvp", "secret" to m.pcSecret(), "lock" to true))
        m.connections.linkKey = asked.text("secret")
        until { stage("joining").getBoolean("joining") }
        stage("allow")
        val kept = ask(pc("joined")).obj("pc")
        on { run { joined(asked.text("profile"), kept) } }
        until { m.mirrored && !m.locked && m.edits && m.stamp > 0 }
        ready()
    }

    private fun knowPc() {
        havePc()
        on { selectProfile(mine) }
        until { m.profile == mine && !m.locked }
        on { run { remote.load() } }
        assertEquals(listOf("t4hz9wqm"), m.remote.pcs.map { it.text("name") })
        ask(pc("open", "id" to m.remote.pcs.single().text("id"), "secret" to m.connections.linkKey, "lock" to true))
        until { ask(pc("list")).rows("pcs").single().text("state") == "open" }
        on { run { remote.load() } }
    }

    @Test fun theCodeOfAPcIsTypedAndTheWaitIsStopped() {
        standBeforeThePc()
        type("pc-code", "k7o2m")
        until { ui.onNodeWithTag("pc-code").fetchSemanticsNode().config[SemanticsProperties.EditableText].text == "K702 M" }
        capture("pc-code")
        join()
        capture("pc-joining")
        tap("pc-stop")
        await("pc-code")
    }

    private fun joinPc() {
        standBeforeThePc()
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

    @Test fun aPcThatKnocksIsRefusedAndThenJoined() = joinPc()

    @Test fun aJoinedPcIsConnectedInTheSettings() {
        knowPc()
        open("Remote", "pcs")
        await("pc-state")
        until { ui.onAllNodesWithTag("pc-state", true).fetchSemanticsNodes().any { "接続中" in it.config[SemanticsProperties.Text].joinToString() } }
        assertFalse(prefs.all.values.any { m.connections.linkKey in it.toString() })
        tap("pc-menu")
        tap("menu:名前を変更")
        name("m2c7yd8r")
        until { m.remote.pcs.single().text("name") == "m2c7yd8r" }
        capture("settings-pcs")
        tap("pc-menu")
        tap("menu:登録を取り消す")
        tap("confirm")
        until { m.remote.pcs.isEmpty() }
    }

    private fun service() = m.minds[m.mindKey()]?.said?.obj("service")?.text("id")

    private fun setOnThePc(set: Seat.() -> Unit, done: () -> Boolean) {
        on { Seat(this).set() }
        until(done)
    }

    private fun openServices() {
        tap("model")
        tap("sheet-service")
    }

    private fun aiOfThePc() {
        havePc()
        on { settings("AiModel") }
        await("service")
        await("model")
    }

    @Test fun theModelOfThePcIsShownAndChosenOnThePhone() {
        havePc()
        on { openChat(base.text("mainBotId")) }
        until { ui.onAllNodesWithText("n3v8qd").fetchSemanticsNodes().isNotEmpty() }
        capture("mirror-bot")
        tap("model")
        tap("sheet-models")
        tap("model:w5t2kr")
        until { ui.onAllNodesWithText("w5t2kr").fetchSemanticsNodes().isNotEmpty() }
    }

    @Test fun aLongModelNameOfThePcIsReadBySlidingTheList() {
        havePc()
        on { openChat(base.text("mainBotId")) }
        tap("model")
        tap("sheet-models")
        await("model:h4kq9zr2mw7xv3nd8tj5bp6fy1sg0cl9ae2uo4ik7rz3qm8wx5vh1nt6")
        val row = ui.onNodeWithTag("model:h4kq9zr2mw7xv3nd8tj5bp6fy1sg0cl9ae2uo4ik7rz3qm8wx5vh1nt6")
        val before = row.getUnclippedBoundsInRoot()
        assertTrue(before.width > ui.onRoot().getUnclippedBoundsInRoot().width)
        assertTrue(before.width < ui.onRoot().getUnclippedBoundsInRoot().width * 1.6f)
        ui.onNodeWithTag("pick-list").performTouchInput { swipe(Offset(200.dp.toPx(), 20f), Offset(20f, 20f)) }
        until { row.getUnclippedBoundsInRoot().left < before.left }
    }

    @Test fun theDepthAndTheSpeedOfThePcAreChosenInTheSettings() {
        aiOfThePc()
        tap("effort:high")
        until { minds() == "high" }
        tap("fast:on")
        until { knob("fast") == "on" }
        capture("mirror-ai")
        assertTrue(ui.onAllNodesWithTag("setting:AiServer").fetchSemanticsNodes().isEmpty())
    }

    @Test fun aLocalServiceOfThePcShowsItsServer() {
        aiOfThePc()
        val before = m.stamp
        tap("service")
        tap("service:local")
        until { service() == "local" }
        await("text:AiServer")
        await("key-state")
        assertTrue(ui.onAllNodesWithTag("setting:AiEffort").fetchSemanticsNodes().isEmpty())
        assertEquals(before, m.stamp)
        capture("mirror-local")
    }

    @Test fun theServerOfALocalServiceOfThePcIsChosen() {
        aiOfThePc()
        setOnThePc({ service("local") }) { service() == "local" }
        tap("server:http://w8r3kd.example:11434")
        until { m.minds[m.mindKey()]?.said?.obj("rows")?.obj("AiServer")?.text("value") == "http://w8r3kd.example:11434" }
        tap("server-search")
        tap("service")
        tap("service:claude")
        until { ui.onAllNodesWithTag("setting:AiServer").fetchSemanticsNodes().isEmpty() }
        await("setting:AiEffort")
    }

    private fun tunedChatOfThePc() {
        havePc()
        setOnThePc({ effort("high") }) { minds() == "high" }
        setOnThePc({ param("fast", "on") }) { knob("fast") == "on" }
        on { openChat(base.text("mainBotId")) }
        tap("model")
        tuned("high　Fast")
    }

    @Test fun theSettingsOfTheModelOfThePcAreChosenInTheChat() {
        tunedChatOfThePc()
        tap("sheet-effort")
        capture("model-settings")
        tap("context:1m")
        tap("sheet-back")
        tuned("high　1M　Fast")
        tap("sheet-effort")
        tap("fast:off")
        tap("sheet-back")
        tuned("high　1M")
    }

    @Test fun theSettingsOfTheModelOfThePcAreShownInTheDark() {
        tunedChatOfThePc()
        on { act("theme", "value" to "dark") }
        tap("sheet-effort")
        await("context:1m")
        capture("model-settings-dark")
    }

    @Test fun theDepthsOfALocalModelAreOnlyTheOnesItHas() {
        val (local, api) = listOf("local", "custom").map { id -> services().first { it.text("id") == id } }
        assertEquals(emptyList<Pair<String, String>>(), m.levels(local, Connection.make(local), "q7xk2mvp"))
        assertEquals(listOf("default", "low", "medium", "high", "xhigh", "max"), m.levels(api, Connection.make(api), "q7xk2mvp").map { it.first })
    }

    private fun state(told: String) =
        ui.onAllNodes(hasTestTag("sync-now") and hasContentDescription(told, substring = true)).fetchSemanticsNodes().isNotEmpty()

    private fun tuned(told: String) = until { ui.onAllNodes(hasTestTag("sheet-effort") and hasContentDescription("モデルの設定: $told")).fetchSemanticsNodes().isNotEmpty() }

    private fun knob(id: String) = m.minds[m.mindKey()]?.said?.rows("controls")?.firstOrNull { it.text("id") == id }?.text("value")

    private fun minds() = m.minds[m.mindKey()]?.said?.text("effort")

    @Test fun theContextStandsInTheChat() {
        val bot = ask(screen("base")).text("mainBotId")
        answering("still")
        on { openChat(bot) }
        say(bot, CAT)
        await("usage")
        ui.onNodeWithTag("usage").assertContentDescriptionContains("コンテキスト", substring = true)
        tap("usage")
        ui.onNodeWithText("ツール定義", useUnmergedTree = true).assertIsDisplayed()
        capture("usage-context")
    }

    @Test fun theUsageOfThePlanStandsInTheChat() {
        havePc()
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

    private fun aChatOfThePc(): Talk {
        havePc()
        val chat = stage("turns").text("chat")
        val bot = mainBot()
        until { ask(screen("chats", "q" to "")).rows("rows").any { it.text("id") == chat } }
        on { openChat(bot, chat) }
        await("choices")
        return m.talk(bot)
    }

    @Test fun aSignedOutServiceOfThePcIsSignedInFromATerminal() {
        havePc()
        val chat = stage("signed_out").text("chat")
        val bot = mainBot()
        until { ask(screen("chats", "q" to "")).rows("rows").any { it.text("id") == chat } }
        on { openChat(bot, chat) }
        await("sign-in")
        capture("turns-sign-in")
        tap("sign-in")
        until { m.window.place.kind == "terminal" && (m.window.terminal.pane as? Far)?.terminal != null }
    }

    private fun seen(tag: String) = ui.onNodeWithTag("history").performScrollToNode(hasTestTag(tag))

    @Test fun everythingAChatOfThePcHoldsIsShown() {
        aChatOfThePc()
        capture("turns-end")
        seen("refs")
        until { ui.onAllNodesWithTag("file:h7wq3z.bmp", true).fetchSemanticsNodes().any { it.size.width == it.size.height } }
        capture("turns")
        ui.onNodeWithText("（編集済み）", useUnmergedTree = true).assertExists()
    }

    @Test fun aPictureInAChatOfThePcOpensInAnotherApp() {
        aChatOfThePc()
        seen("refs")
        await("file:h7wq3z.bmp")
        val chooser = InstrumentationRegistry.getInstrumentation().addMonitor(IntentFilter(Intent.ACTION_CHOOSER), null, true)
        hold("file:h7wq3z.bmp")
        capture("picture-menu")
        tap("menu:ほかのアプリで開く")
        until { chooser.hits == 1 }
        InstrumentationRegistry.getInstrumentation().removeMonitor(chooser)
    }

    @Test fun whatAChatOfThePcNoLongerHasIsTold() {
        val talk = aChatOfThePc()
        seen("refs")
        tap("ref:k92cvb")
        until { talk.fault == "タスク「k92cvb」は削除されています" }
        on { talk.fault = "" }
        tap("file:b8nq3v.txt")
        until { "b8nq3v.txt" in m.layers.notice?.text.orEmpty() }
    }

    @Test fun theAgentsOfAChatOfThePcAreShownInTheDark() {
        aChatOfThePc()
        seen("agents")
        ui.onNodeWithText("y9fz3w", useUnmergedTree = true).assertExists()
        on { act("theme", "value" to "dark") }
        capture("turns-dark")
    }

    @Test fun theAnswerOfAnAgentOfThePcIsOpened() {
        aChatOfThePc()
        seen("replied")
        tap("open:Claude Code の返事")
        ui.onAllNodesWithText("どこで生れたか").onLast().assertExists()
        capture("turns-talk")
    }

    @Test fun theWorkOfAnAgentOfThePcGoesOnInATerminal() {
        aChatOfThePc()
        seen("replied")
        tap("continue-run")
        until { m.window.place.kind == "terminal" && (m.window.terminal.pane as? Far)?.terminal != null }
    }

    @Test fun theTabsOfThePcStandInTheRowOfThePhone() {
        havePc()
        on { window.go(Place("terminal")) }
        val terminal = m.window.terminal
        tap("pane-add")
        await("pc-new")
        tap("pc-new")
        until { terminal.panes.map { it.kind } == listOf("terminal") && (terminal.pane as? Far)?.terminal != null }
        val far = terminal.pane as Far
        tap("pane-add")
        tap("pane-page")
        until { terminal.panes.map { it.kind } == listOf("terminal", "browser") && m.window.place == Place("browser") }
        val page = terminal.pane as Web
        assertTrue(page.tab > 0)
        capture("pc-row")
        ask(link("ask", "id" to far.pc, "ask" to json("do" to "strip", "strip" to "show", "tab" to far.terminal)))
        until { terminal.pane === far && m.window.place == Place("terminal") }
        fun move(url: String) = ask(link("ask", "id" to far.pc, "ask" to json("do" to "strip", "strip" to "page", "tab" to page.tab, "url" to url)))
        move("https://q7xk2mvp.example/")
        until { terminal.pane === page && browsing(ui.activity, m.window).aim == "https://q7xk2mvp.example/" }
        move("http://q7xk2mvp.example/")
        until { browsing(ui.activity, m.window).away == "http://q7xk2mvp.example/" }
        move("https://q7xk2mvp.example/")
        until { browsing(ui.activity, m.window).away.isEmpty() }
        on { terminal.select(1) }
        move("http://w8dk3r.example/")
        until { browsing(ui.activity, m.window).away == "http://w8dk3r.example/" }
        tap("pane-close:1")
        until { terminal.panes.toList() == listOf(far) }
        val row = ask(link("wait", "id" to far.pc)).obj("strip")
        assertEquals(listOf(far.terminal), row.rows("tabs").map { it.getLong("tab") })
        tap("pane-close:0")
        until { terminal.behind.any { it.getLong("tab") == far.terminal } }
        tap("pane-background")
        tap("behind:${far.terminal}")
        until { (terminal.pane as? Far)?.terminal == far.terminal }
    }

    @Test fun aPageOpensOnThePcWhoseRowIsEmpty() {
        havePc()
        on { window.go(Place("browser")) }
        until { ((m.window.terminal.pane as? Web)?.tab ?: 0L) > 0 }
        assertEquals(listOf("browser"), m.window.terminal.panes.map { it.kind })
    }

    @Test fun aTaskInAChatOfThePcIsOpened() {
        aChatOfThePc()
        seen("refs")
        tap("ref:q7xk2m")
        until { m.window.task.isNotEmpty() }
    }

    @Test fun aListThatJumpedFromItsEndStaysThere() {
        val scroll = LazyListState()
        val perch = Perch(m, scroll)
        ui.runOnUiThread {
            ui.activity.setContent {
                LaunchedEffect(Unit) { perch.follow("w8dk3r", false, false, 0) }
                LaunchedEffect(Unit) { perch.pin() }
                LazyColumn(Modifier.height(100.dp), scroll) { items(20) { Box(Modifier.height(40.dp)) } }
            }
        }
        until { scroll.firstVisibleItemIndex > 0 && !scroll.canScrollForward && !perch.away }
        ui.waitForIdle()
        ui.runOnUiThread { scroll.requestScrollToItem(0) }
        until { perch.away }
        assertEquals(0, scroll.firstVisibleItemIndex)
    }

    @Test fun aProfileOfThePcOpensOnThePhone() {
        write("k92cvb")
        havePc()
        val key = m.profile
        until { m.profiles.text(key) == "g6r1nxkd" }
        until { Look.scene == "sky" }
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        ui.onNodeWithText("k92cvb").assertDoesNotExist()
    }

    @Test fun aTaskWrittenOnThePhoneIsAddedToTheProfileOfThePc() {
        havePc()
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        await("fab")
        val before = System.currentTimeMillis()
        val list = theList()
        writeATask("w8dk3r")
        tap("quick-submit")
        until { "w8dk3r" in ask(screen("list", "scope" to "all")).toString() }
        until { runCatching { list.performScrollToNode(hasText("w8dk3r")) }.isSuccess }
        ui.onNodeWithText("w8dk3r").assertIsDisplayed()
        list.performScrollToNode(hasText(CAT))
        until { ask(far("info")).optLong("at") > before }
    }

    @Test fun theStateOfTheSyncIsShownWhileTheProfileOfThePcIsUpdated() {
        havePc()
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        await("fab")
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
    }

    @Test fun theSettingsOfThePcAreListedAndItsBotOpens() {
        havePc()
        val rows = { shown: JSONObject -> shown.rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }.map { it.text("id") } }
        val pages = rows(ask(screen("settings", "q" to "")))
        assertTrue(pages.containsAll(listOf("TaskStatus", "WorkspaceSettings", "AiBots", "AiAutoRun", "AiRoutines", "AlertTimed", "People", "McpKeys", "LockOn")))
        on { settings("AiBots", base.text("mainBotId")) }
        await("setting:AiBots")
        await("bot-name-input")
        capture("mirror-bot-settings")
    }

    @Test fun theKeyAndTheNameOfAServiceAreKeptOnThePc() {
        havePc()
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
    }

    @Test fun theAccountOfThePcIsReadFromThePhone() {
        havePc()
        on { settings("AiGithub") }
        tap("github-read")
        ui.onNodeWithText("@w8r3kd").assertIsDisplayed()
        capture("mirror-github")
        on { layers.clear() }
    }

    @Test fun theConnectionsOfThePcOpenOnThePhone() {
        havePc()
        on { settings("McpConnection") }
        await("setting:McpHttp")
        capture("mirror-http")
        on { layers.clear() }
        on { settings("Sync") }
        await("setting:CalDav")
        capture("mirror-caldav")
        on { layers.clear() }
    }

    @Test fun theSwitchesOfThePcAreTurnedFromThePhone() {
        havePc()
        val live = { id: String -> ask(screen("settings", "q" to "")).rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }.first { it.text("id") == id } }
        on { settings("Pc") }
        await("setting:PcDownload0")
        tap("switch:PcDownload1")
        until { live("PcDownload1").text("value") == "true" }
        await("wipe:PcBrowserData")
        capture("mirror-pc")
        on { layers.clear() }
    }

    @Test fun aPluginOfThePcIsApprovedOnThePhone() {
        havePc()
        on { settings("Plugins") }
        tap("plugin-switch:k92cvb")
        tap("plugin-approve")
        await("plugin-folders")
        ui.onNodeWithTag("plugin-folder-remove:/n4rj9w/t8mz4q").assertExists()
        capture("mirror-plugins")
        on { layers.clear() }
        until { ask(native("plugin", "command" to "list")).rows("packages").first().optBoolean("enabled") }
    }

    private fun fetchedPlugin() = ask(native("plugin", "command" to "list")).rows("packages").firstOrNull { it.text("folder") == "q7xk2mvp" }

    @Test fun aPluginFromAUrlIsKeptAfterTheWarningAndUpdated() {
        havePc()
        on { settings("Plugins") }
        tap("plugin-add")
        tap("menu:URL")
        type("plugin-url", "https://q7xk2mvp.example/w5c8hz.toml")
        tap("plugin-url-fetch")
        await("plugin-warning")
        assertEquals(null, fetchedPlugin())
        capture("plugin-warning")
        tap("plugin-keep")
        until { fetchedPlugin() != null }
        val kept = checkNotNull(fetchedPlugin())
        assertFalse(kept.optBoolean("enabled"))
        tap("plugin-update:${kept.text("id")}")
        tap("plugin-keep")
        until { fetchedPlugin()?.text("version") == "2" && !shown("plugin-keep") }
        capture("plugin-updated")
        on { layers.clear() }
    }

    private fun takeOffered(): String {
        havePc()
        stage("offer")
        await("take-yes")
        return m.profile
    }

    private fun taken(far: String) {
        until { !m.mirrored && !m.locked && m.profiles.text(m.profile) == "g6r1nxkd" && m.layers.stack.isEmpty() && !m.taker.busy }
        val own = m.profile
        assertTrue(CAT in ask(screen("list", "scope" to "all")).toString())
        assertEquals("r5vbn8qk", m.connections.read("option.claude.$own")?.token)
        assertFalse(m.profiles.has(far))
        on { selectProfile(mine) }
        until { m.profile == mine && !m.locked }
        on { forgetProfile(own) }
    }

    private fun leftOnThePc(far: String) {
        until { stage("refused").getBoolean("refused") }
        until { m.layers.stack.isEmpty() && !m.taker.busy }
        assertTrue(m.mirrored)
        assertEquals(far, m.profile)
    }

    @Test fun aProfileOfThePcIsTakenByThePhone() {
        val far = takeOffered()
        capture("take")
        tap("take-yes")
        taken(far)
    }

    @Test fun aRefusedProfileStaysOnThePc() {
        val far = takeOffered()
        tap("take-no")
        leftOnThePc(far)
    }

    @Test fun aProfileStoppedOnItsWayStaysOnThePc() {
        val far = takeOffered()
        stage("hold")
        try {
            tap("take-yes")
            await("take-stop")
            capture("take-running")
            tap("take-stop")
            leftOnThePc(far)
        } finally { stage("go") }
    }

    @Test fun aProfileIsTakenAfterTheConnectionIsLost() {
        val far = takeOffered()
        stage("drop")
        tap("take-yes")
        taken(far)
    }

    @Test fun aPhoneThatOnlyReadsHasNothingToWriteWith() {
        havePc()
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        await("fab")
        stage("view")
        until { state("閲覧のみ") }
        until { !shown("fab") && !shown("quick-add") }
        capture("mirror-view")
        on { openChat(base.text("mainBotId")) }
        until { !shown("message") }
        on { window.go(Place("list", "all")) }
        stage("edit")
        until { shown("fab") && !state("閲覧のみ") }
    }

    @Test fun theProfileOfThePcIsReadWhileThePcIsAway() {
        havePc()
        write("w8dk3r")
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        await("fab")
        until { "w8dk3r" in ask(screen("list", "scope" to "all")).toString() }
        stage("off")
        until { state("オフライン") }
        until { !m.edits && !shown("fab") }
        assertTrue("w8dk3r" in ask(screen("list", "scope" to "all")).toString())
        ui.onAllNodesWithText(CAT).onFirst().assertIsDisplayed()
        assertTrue(state("最終同期"))
        capture("mirror-away")
        on { window.go(Place("list", "all")) }
        stage("on")
        until { m.edits && shown("fab") && !state("オフライン") }
    }

    @Test fun aMessageStaysUnsentWhileThePcIsAway() {
        havePc()
        stage("off")
        until { state("オフライン") }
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
        assertNull(m.layers.notice)
        capture("mirror-away-told")
    }

    @Test fun theProfileOfThePcIsHiddenUntilThePcHasALock() {
        havePc()
        val key = m.profile
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        await("fab")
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
    }

    @Test fun theNameOfAProfileOfThePcIsItsOwnUntilItFollowsThePc() {
        havePc()
        val key = m.profile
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
    }

    @Test fun theProfileOfThePcOpensAfterTheLock() {
        havePc()
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        await("fab")
        ui.runOnUiThread { m.lock() }
        await("unlock")
        ui.onNodeWithText(CAT).assertDoesNotExist()
        unlock()
        until { m.edits && shown("fab") }
    }

    @Test fun theProfileOfThePcNeedsTheLockOfThePhone() {
        havePc()
        on { window.go(Place("list", "all")) }
        until { ui.onAllNodesWithText(CAT).fetchSemanticsNodes().isNotEmpty() }
        await("fab")
        change("app_icon", "icon" to "squirrel")
        locks(false)
        await("needs-lock")
        ui.onNodeWithTag("app-mark-icon", true).assertExists()
        ui.onNodeWithText(CAT).assertDoesNotExist()
        assertThrows(IllegalStateException::class.java) { ask(screen("list", "scope" to "all")) }
        capture("mirror-needs-lock")
        locks(true)
        until { !m.locked && m.edits && shown("fab") }
    }

    @Test fun aProfileOfThePcIsRemovedFromThePhone() {
        havePc()
        val key = m.profile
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

    @Test fun wordsAreTypedIntoATerminalOfThePc() {
        val pane = terminalOfPc()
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
        val tabs = ui.onNodeWithTag("pane-list").fetchSemanticsNode().boundsInRoot
        assertNotEquals(PAPER.toArgb(), screenshot().getPixel(tabs.left.toInt(), tabs.top.toInt()))
    }

    @Test fun aDoubleTapOnATerminalOfThePcOffersToPaste() {
        val pane = terminalOfPc()
        ui.runOnUiThread { m.copy("q7xk2mvp") }
        ui.onNodeWithTag("pc-screen").performTouchInput { click() }
        ui.waitForIdle()
        assertFalse(shown("menu:貼り付け"))
        ui.onNodeWithTag("pc-screen").performTouchInput {
            advanceEventTime(1000)
            doubleClick()
        }
        tap("menu:貼り付け")
        until { "$ q7xk2mvp" in pane.sheet.text().lines() }
        ui.onNodeWithTag("pc-screen").performTouchInput {
            advanceEventTime(1000)
            doubleClick()
        }
        await("menu:貼り付け")
        ui.runOnUiThread { pane.press("enter") }
        until { !shown("menu:貼り付け") }
    }

    @Test fun aTapOnTheCursorOfATerminalOfThePcOffersToPaste() {
        val pane = terminalOfPc()
        ui.runOnUiThread { m.copy("q7xk2mvp") }
        ui.onNodeWithTag("pc-screen").performTouchInput { click() }
        ui.waitForIdle()
        assertFalse(shown("menu:貼り付け"))
        ui.onNodeWithTag("pc-screen").performTouchInput {
            advanceEventTime(1000)
            click(topLeft + Offset(u(32).toPx(), u(12).toPx()))
        }
        tap("menu:貼り付け")
        until { "$ q7xk2mvp" in pane.sheet.text().lines() }
    }

    @Test fun aTapOnATerminalOfThePcClicksInAProgramThatTakesTheMouse() {
        val pane = terminalOfPc()
        ui.runOnUiThread {
            pane.type("mouse")
            pane.press("enter")
        }
        until { "$ mouse" in pane.sheet.text().lines() }
        ui.onNodeWithTag("pc-screen").performTouchInput { click(topLeft + Offset(width / 2f, u(12).toPx())) }
        until { pane.sheet.text().lines().any { it.startsWith("click ") && it.endsWith(" 0") } }
    }

    @Test fun aDoubleTapOnAWordOfATerminalOfThePcPicksIt() {
        val pane = terminalOfPc()
        ui.runOnUiThread { pane.type("q7xk2mvp w3") }
        until { "$ q7xk2mvp w3" in pane.sheet.text().lines() }
        val line = pane.sheet.first + pane.sheet.text().lines().indexOf("$ q7xk2mvp w3")
        ui.runOnUiThread { pane.mark = checkNotNull(pane.sheet.word(GridSpot(line, 4))) }
        await("pick:copy")
        tap("pick:copy")
        until { m.clipboard() == "q7xk2mvp" && !shown("pick:copy") }
        ui.runOnUiThread {
            pane.mark = checkNotNull(pane.sheet.word(GridSpot(line, 4)))
            m.remote.push(pane.pc, "type", "terminal" to checkNotNull(pane.terminal), "text" to "\nseq 90\n")
        }
        until { pane.sheet.text().lines().let { rows -> "90" in rows && rows.none { "q7xk2mvp" in it } } }
        ui.runOnUiThread { assertEquals("q7xk2mvp", pane.sheet.text(checkNotNull(pane.mark))) }
        ui.runOnUiThread { pane.mark = pane.sheet.all() }
        await("pick:all")
        ui.runOnUiThread { pane.press("enter") }
        until { !shown("pick:copy") }
    }

    private fun terminalOfPc(): Far {
        knowPc()
        on { window.go(Place("terminal")) }
        tap("pane-add")
        await("pc-new")
        capture("pc-places")
        tap("pc-new")
        val pane = m.window.terminal.pane as Far
        until { "$" in pane.sheet.text() }
        return pane
    }

    private fun readBack(pane: Far) {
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
    }

    @Test fun whatThePcPrintedIsReadBack() {
        val pane = terminalOfPc()
        readBack(pane)
        assertFalse("90" in pane.sheet.text().lines())
        for (under in 0..1) assertFalse(pane.sheet.line(pane.sheet.first + pane.sheet.rows + under).isNullOrEmpty())
        val back = pane.sheet.back
        ui.onNodeWithTag("pc-screen").performTouchInput { swipeDown() }
        until { pane.sheet.back > back }
        tap("key:ctrl")
        ui.runOnUiThread { pane.type("c") }
        until { pane.sheet.back == 0 && "$ ^C" in pane.sheet.text().lines() }
        assertTrue(pane.ctrl)
        ui.runOnUiThread {
            val typing = checkNotNull(screenOfPc().onCreateInputConnection(EditorInfo()))
            typing.setComposingText("ｑ", 1)
            typing.setComposingText("あ", 1)
        }
        tap("key:tab")
        until { "$ [ctrl+q][ctrl+a][ctrl+tab]" in pane.sheet.text().lines() }
        tap("key:break")
        assertTrue(pane.ctrl)
        tap("key:ctrl")
        ui.runOnUiThread { pane.type("c") }
        until { pane.sheet.text().lines().last() == "$ c" }
        assertFalse(pane.ctrl)
    }

    @Test fun aPinchZoomsTheTerminalOfThePcAndKeepsItsSize() {
        val pane = terminalOfPc()
        val grid = pane.grid
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        fun pinch(from: Float, to: Float) = ui.onNodeWithTag("pc-screen").performTouchInput {
            pinch(center - Offset(width * from, 0f), center - Offset(width * to, 0f), center + Offset(width * from, 0f), center + Offset(width * to, 0f))
        }
        fun letters() = screenOfPc().let { view -> view.javaClass.getDeclaredField("cell").apply { isAccessible = true }.getFloat(view) }
        val usual = letters()
        pinch(.1f, .2f)
        until { TerminalZoom.kept(context) > 1.5f }
        assertEquals(grid, pane.grid)
        val spread = letters()
        assertTrue(spread > usual)
        val kept = TerminalZoom.kept(context)
        on { window.go(Place("list", "all")) }
        until { !shown("pc-screen") }
        on { window.go(Place("terminal")) }
        await("pc-screen")
        assertEquals(spread, letters())
        assertEquals(kept, TerminalZoom.kept(context))
        pinch(.4f, .1f)
        until { TerminalZoom.kept(context) < 1f }
        assertEquals(grid, pane.grid)
        ui.runOnUiThread { pane.type("seq 90\n") }
        until { pane.sheet.back > 0 && pane.sheet.cursor?.let { it.y >= pane.sheet.rows } == true }
        context.getSharedPreferences("profiles", 0).edit().remove(TerminalZoom.KEY).apply()
    }

    @Test fun aKeyIsSentAsTheFingerLandsAndAnArrowRepeatsWhileHeld() {
        val pane = terminalOfPc()
        fun sent(key: String) = pane.sheet.text().split("[$key]").size - 1
        val left = ui.onNodeWithTag("key:left")
        val tab = ui.onNodeWithTag("key:tab")
        left.performTouchInput { down(center) }
        left.performTouchInput { cancel() }
        until { sent("left") == 1 }
        tab.performTouchInput { down(center) }
        until { sent("tab") == 1 }
        tab.performTouchInput {
            advanceEventTime(600)
            up()
        }
        left.performTouchInput { down(center) }
        until {
            ui.mainClock.advanceTimeBy(100)
            sent("left") > 3
        }
        left.performTouchInput { up() }
        ui.waitForIdle()
        Thread.sleep(400)
        val all = sent("left")
        ui.mainClock.advanceTimeBy(500)
        Thread.sleep(200)
        assertEquals(all, sent("left"))
        assertEquals(1, sent("tab"))
    }

    @Test fun thePlaceReadStaysWhileThePcPrints() {
        val pane = terminalOfPc()
        readBack(pane)
        repeat(3) {
            val (back, seen) = pane.sheet.back to pictureOfPc()
            stage("print")
            until { pane.sheet.back == back + 5 }
            assertTrue(seen.sameAs(pictureOfPc()))
        }
    }

    @Test fun thePlaceReadStaysWhenThePcIsCutOff() {
        val pane = terminalOfPc()
        readBack(pane)
        val (parked, kept) = pane.sheet.back to pictureOfPc()
        stage("cut")
        stage("print")
        until { pane.sheet.back == parked + 5 && !shown("pc-waiting") }
        assertTrue(kept.sameAs(pictureOfPc()))
    }

    @Test fun aTerminalOfThePcThatEndedStartsAgain() {
        val pane = terminalOfPc()
        ui.runOnUiThread { pane.type("exit\n") }
        tap("pc-restart")
        until { !pane.exited }
    }

    @Test fun aTerminalOfThePcIsUsedInTwoWindows() {
        val pane = terminalOfPc()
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
    }

    @Test fun aTerminalOfThePcIsEndedAndOpenedAgain() {
        val pane = terminalOfPc()
        tap("terminal-menu")
        tap("menu:ターミナルを終了")
        tap("confirm")
        until { pane.gone }
        tap("pc-new")
        until { pane.terminal != null && "$" in pane.sheet.text() }
    }

    @Test fun aTerminalOfThePcWaitsInTheBackgroundUntilItIsEnded() {
        val pane = terminalOfPc()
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
    }

    private fun waitForAnApproval(): Pair<String, Talk> {
        knowPc()
        val bot = m.shell.rows("bots").first().text("id")
        answering("shell")
        on { openChat(bot) }
        val talk = m.talk(bot)
        val pc = m.remote.pcs.single().text("id")
        until { talk.pc == pc }
        type("message", NAMELESS)
        tap("送信")
        await("pc-ask")
        capture("pc-ask")
        return bot to talk
    }

    @Test fun aBotRunsCommandsOnThePcAfterTheyAreApproved() {
        val (_, talk) = waitForAnApproval()
        tap("pc-allow")
        until { talk.steps.any { it.text("s") == "done" } && talk.asks != null }
        ui.onNodeWithTag("step-lines").assertDoesNotExist()
        capture("pc-steps")
        tap("steps")
        await("step-lines")
        capture("pc-steps-open")
        ui.onAllNodesWithTag("step").onFirst().performTouchInput { longClick() }
        ui.waitForIdle()
        tap("menu:コピー")
        until { m.clipboard().contains(talk.steps.first().text("t")) }
        tap("steps")
        until { !shown("step-lines") }
        tap("停止")
        until { !talk.running }
        assertTrue(talk.history.any { it.text("kind") == "tools" })
    }

    @Test fun theApprovalWaitsWhileItsWindowIsClosed() {
        val (bot, talk) = waitForAnApproval()
        on {
            addWindow()
            closeWindow(0)
        }
        assertFalse(shown("pc-ask"))
        on { openChat(bot) }
        await("pc-ask")
        assertSame(talk, m.talk(bot))
    }

    @Test fun aRoutineRunsCommandsWithoutAskingInItsOwnChat() {
        val (bot, talk) = waitForAnApproval()
        val routine = change("make", "kind" to "routine", "workspace" to null).text("id")
        for ((key, value) in listOf("bot" to bot, "prompt" to CAT, "enabled" to false)) change("put", "kind" to "routine", "id" to routine, "key" to key, "value" to value)
        on {
            addWindow()
            closeWindow(0)
            runRoutine(bot, routine, "")
        }
        val turn = m.talk(bot)
        assertNotSame(talk, turn)
        until { turn.steps.any { it.text("s") == "done" } }
        assertNull(turn.asks)
        assertFalse(shown("pc-ask"))
        tap("停止")
        until { !turn.running }
        on { openChat(bot, talk.id) }
        await("pc-ask")
        assertSame(talk, m.talk(bot))
    }

    @Test fun theApprovalWaitsWhileAnotherProfileIsOpen() {
        val (bot, talk) = waitForAnApproval()
        on { addProfile() }
        assertTrue(m.talks.isEmpty())
        on { selectProfile(mine) }
        unlock()
        on { openChat(bot) }
        await("pc-ask")
        assertSame(talk, m.talk(bot))
    }

    @Test fun theShellOfTheBotIsChosenInTheSettings() {
        knowPc()
        val bot = m.shell.rows("bots").first().text("id")
        answering("shell")
        on { openChat(bot) }
        val talk = m.talk(bot)
        val pc = m.remote.pcs.single().text("id")
        until { talk.pc == pc }
        on { settings("AiBehavior") }
        for ((tag, text, used) in listOf(Triple("shell:off", "使わない", ""), Triple("shell:$pc:sh", "t4hz9wqm　sh", pc), Triple("shell:auto", "自動", pc))) {
            tap("menu:AiShell")
            await(tag)
            if (tag == "shell:$pc:sh") capture("ai-shell")
            tap(tag)
            until { ui.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() && talk.pc == used }
        }
    }

    @Test fun theAccountOfGithubIsReadFromTheChosenPlace() {
        knowPc()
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
    }

    @Test fun waitingToSignInToGithubAndCancellingLeaveNothingWorking() {
        open("AiGithub", "github-in")
        ui.runOnUiThread {
            m.github.signIn()
            assertEquals(0, m.working)
        }
        await("github-waiting")
        ui.runOnUiThread {
            assertTrue(m.github.waiting)
            assertEquals(0, m.working)
        }
        tap("github-cancel")
        await("github-in")
        ui.runOnUiThread {
            assertFalse(m.github.waiting)
            assertEquals(0, m.working)
        }
    }

    @Test fun aMessageSentAsTheScreenLocksIsKept() {
        knowPc()
        val bot = m.shell.rows("bots").first().text("id")
        answering("shell")
        on { openChat(bot) }
        val talk = m.talk(bot)
        val pc = m.remote.pcs.single().text("id")
        until { talk.pc == pc }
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
    }

    @Test fun theAnswerEndsWithTheScreen() {
        knowPc()
        val bot = m.shell.rows("bots").first().text("id")
        answering("shell")
        on { openChat(bot) }
        val talk = m.talk(bot)
        val pc = m.remote.pcs.single().text("id")
        until { talk.pc == pc }
        on { m.talk(bot).send(CAT) }
        await("pc-ask")
        val (path, watch) = m.path to link("watch", "chat" to m.talk(bot).id, "after" to 0).toString()
        fun going() = JSONObject(Main.call(path, watch)).optBoolean("running")
        assertTrue(going())
        ui.runOnUiThread { ui.activity.viewModelStore.clear() }
        until { !going() }
    }

    private fun openTheAgentOfThePc(): String {
        knowPc()
        val service = services().first { it.text("kind") == "agent" }
        on {
            wanted = service.text("id")
            keep(service, Connection.make(service).copy(model = "y9fz3wqd"))
        }
        val bot = m.shell.rows("bots").first().text("id")
        on { openChat(bot) }
        return bot
    }

    @Test fun aBotAnswersThroughAnAcpAgentOfThePc() {
        val bot = openTheAgentOfThePc()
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
    }

    @Test fun theModelAndTheDepthOfAnAcpAgentAreChosen() {
        knowPc()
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
        until { Seat(m) { m.fitting }.served().let { listOf(it.id, it.model, it.effort) } == listOf(service, "y9fz3wqd", "ultra") }
        ui.onNodeWithTag("effort:low").assertDoesNotExist()
        capture("acp-settings")
        on { layers.clear() }
    }

    @Test fun theAnswerOfAnAcpAgentIsStopped() {
        val bot = openTheAgentOfThePc()
        type("message", CAT)
        tap("送信")
        until { m.talk(bot).writing.isNotEmpty() }
        tap("停止")
        until { !m.talk(bot).running }
        assertTrue(m.talk(bot).history.last().text("text").startsWith("中止しました"))
    }

    @Test fun anAcpAgentDoesNotAnswerAPhoneThatOnlyReads() {
        val bot = openTheAgentOfThePc()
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

    @Test fun aWholeDayEventIsWrittenAndRead() = withCalendar { calendar ->
        val resolver = app.contentResolver
        val day = LocalDate.now().plusDays(33)
        val whole = json("title" to CAT, "description" to NAMELESS, "start" to "$day", "due" to "${day.plusDays(1)}")
        val event = writeEvent(resolver, calendar, whole, "")
        assertEquals(whole.with("id" to event, "alarms" to JSONArray()).toString().length, events(resolver, calendar).single().toString().length)
        assertEquals(listOf("$day", "${day.plusDays(1)}"), events(resolver, calendar).single().let { listOf(it.text("start"), it.text("due")) })
    }

    @Test fun aWholeDayBecomesAnHourOfTheSameEvent() = withCalendar { calendar ->
        val resolver = app.contentResolver
        val day = LocalDate.now().plusDays(33)
        val whole = json("title" to CAT, "description" to NAMELESS, "start" to "$day", "due" to "${day.plusDays(1)}")
        val event = writeEvent(resolver, calendar, whole, "")
        val timed = whole.with("start" to "$day 13:25", "due" to "$day 14:40")
        assertEquals(event, writeEvent(resolver, calendar, timed, event))
        val updated = events(resolver, calendar, setOf(event)).single()
        assertEquals(listOf(CAT, NAMELESS, "$day 13:25", "$day 14:40"), listOf("title", "description", "start", "due").map(updated::text))
    }

    @Test fun anEventYearsAheadIsReadWithItsAlarm() = withCalendar { calendar ->
        val resolver = app.contentResolver
        val day = LocalDate.now().plusDays(33)
        val whole = json("title" to CAT, "description" to NAMELESS, "start" to "$day", "due" to "${day.plusDays(1)}")
        val event = writeEvent(resolver, calendar, whole, "")
        val far = writeEvent(resolver, calendar, whole.with("start" to "${day.plusYears(6)}", "due" to "${day.plusYears(6)}"), "", listOf(10))
        assertEquals(listOf(event, far), events(resolver, calendar).map { it.text("id") })
        assertEquals("[10]", events(resolver, calendar).last().getJSONArray("alarms").toString())
    }

    private fun weekly(calendar: String): List<String> {
        fun at(days: Long) = LocalDate.now().plusDays(days).atTime(9, 0).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
        val series = app.contentResolver.insert(Events.CONTENT_URI, ContentValues().apply {
            put(Events.CALENDAR_ID, calendar.toLong())
            put(Events.TITLE, CAT)
            put(Events.DTSTART, at(-7))
            put(Events.EVENT_TIMEZONE, ZoneId.systemDefault().id)
            put(Events.DURATION, "PT1H")
            put(Events.RRULE, "FREQ=WEEKLY;COUNT=5")
        })!!.lastPathSegment
        return listOf(-7L, 0L, 7L).map { "occurrence.${at(it)}.$series" }
    }

    private fun rounds(calendar: String, vararg links: String) =
        events(app.contentResolver, calendar, links.toSet()).map { listOf(it.text("id"), it.text("title"), it.text("start"), it.text("due")) }

    @Test fun eachRoundOfARepeatingEventIsRead() = withCalendar { calendar ->
        val day = LocalDate.now()
        val (before, now) = weekly(calendar)
        assertEquals(listOf(listOf(now, CAT, "$day 09:00", "$day 10:00")), rounds(calendar))
        assertEquals(listOf(before, now), rounds(calendar, before).map { it[0] })
    }

    @Test fun aRoundOfARepeatingEventIsChangedAlone() = withCalendar { calendar ->
        val day = LocalDate.now()
        val (before, now, later) = weekly(calendar)
        val moved = json("title" to NAMELESS, "description" to "", "start" to "$day 11:00", "due" to "$day 11:30")
        repeat(2) { assertEquals(now, writeEvent(app.contentResolver, calendar, moved, now)) }
        assertEquals(listOf(before, now, later).map { listOf(it, if (it == now) NAMELESS else CAT) }, rounds(calendar, before, later).map { it.take(2) }.sortedBy { it[0] })
        assertEquals(listOf(listOf(now, NAMELESS, "$day 11:00", "$day 11:30")), rounds(calendar))
    }

    private fun calendarTasks() = ask(native("home")).rows("tasks")

    private fun aSpace(): String {
        val space = change("new_workspace").text("id")
        change("rename_workspace", "id" to space, "text" to "m5zx82")
        return space
    }

    private fun anEvent(calendar: String): String {
        val day = LocalDate.now().plusDays(2)
        return writeEvent(app.contentResolver, calendar, json("title" to CAT, "description" to "", "start" to "$day 14:00", "due" to "$day 15:00"), "")
    }

    private fun syncedTask(calendar: String): String {
        app.getSharedPreferences("agenda", 0).edit().putString(mine, JSONArray(listOf(json("calendar" to calendar, "space" to aSpace()))).toString()).commit()
        anEvent(calendar)
        open("Sync", "calendar")
        tap("calendar-sync")
        until { calendarTasks().any { it.text("title") == CAT } }
        return calendarTasks().single { it.text("title") == CAT }.text("id")
    }

    @Test fun aCalendarIsPairedWithAWorkspace() = withCalendar("malakt-mahoz") { calendar ->
        val space = aSpace()
        anEvent(calendar)
        open("Sync", "calendar")
        tap("calendar-start")
        until { ui.onAllNodes(hasTestTag("calendar-sync")).fetchSemanticsNodes().isNotEmpty() }
        await("calendar-list:$calendar")
        tap("calendar-space:$calendar")
        tap("pick:all")
        tap("pick:$space")
        tap("dialog-close")
        tap("calendar-into:$calendar")
        tap("pick:$space")
        capture("calendar")
        val (workspace, into) = listOf("ワークスペース", "追加先").map { ui.onNode(hasText(tr(it)) and hasAnyAncestor(hasTestTag("calendar")), true).fetchSemanticsNode().size.height }
        assertEquals(into, workspace)
        tap("calendar-sync")
        until { calendarTasks().any { it.text("title") == CAT } }
        val task = calendarTasks().single { it.text("title") == CAT }.text("id")
        val form = ask(native("edit", "kind" to "task", "id" to task)).obj("values")
        val day = LocalDate.now().plusDays(2)
        assertEquals(listOf("$day 14:00", "$day 15:00", space), listOf("start", "due", "workspace").map(form::text))
    }

    @Test fun aChangedTaskGoesToItsEvent() = withCalendar("malakt-mahoz") { calendar ->
        val task = syncedTask(calendar)
        val event = events(app.contentResolver, calendar).single().text("id")
        val form = ask(native("edit", "kind" to "task", "id" to task)).obj("values")
        ask(native("save", "kind" to "task", "id" to task, "original" to form, "values" to form.with("title" to NAMELESS)))
        tap("calendar-sync")
        until { events(app.contentResolver, calendar).single().text("title") == NAMELESS }
        tap("calendar-sync")
        assertEquals(1, calendarTasks().size)
        assertEquals(event, events(app.contentResolver, calendar).single().text("id"))
    }

    @Test fun theTasksAndTheEventsStayWhenACalendarIsLetGo() = withCalendar("malakt-mahoz") { calendar ->
        syncedTask(calendar)
        tap("calendar-remove:$calendar")
        capture("calendar-remove")
        tap("confirm")
        until { !shown("calendar-list:$calendar") }
        assertFalse(shown("calendar-sync"))
        assertEquals(1, calendarTasks().size)
        assertEquals(1, events(app.contentResolver, calendar).size)
    }

    @Test fun theDestinationOfTheCalendarStaysAfterTheAppIsReopened() = withCalendar("malakt-mahoz") { calendar ->
        val space = aSpace()
        val kept = { app.getSharedPreferences("agenda", 0).getString(mine, "[]")!! }
        open("Sync", "calendar")
        tap("calendar-start")
        await("calendar-list:$calendar")
        tap("calendar-into:$calendar")
        tap("pick:$space")
        until { JSONArray(kept()).optJSONObject(0)?.text("into") == space }
        val chosen = kept()
        ui.activityRule.scenario.recreate()
        ready()
        open("Sync", "calendar")
        await("calendar-list:$calendar")
        assertEquals(chosen, kept())
    }

    private fun calendarsOfTheApp(): List<String> =
        app.contentResolver.query(Calendars.CONTENT_URI, arrayOf(Calendars._ID), "${Calendars.CALENDAR_DISPLAY_NAME}=?", arrayOf("malakt-mahoz"), null)!!
            .use { rows -> buildList { while (rows.moveToNext()) add(rows.getString(0)) } }

    @Test fun connectingMakesOneCalendarOfTheAppAndMakesItAgainAfterItIsRemovedOnTheDevice() {
        dropTheCalendarOfTheApp()
        try {
            open("Sync", "calendar")
            tap("calendar-start")
            until { calendarsOfTheApp().size == 1 && shown("calendar-sync") }
            val made = calendarsOfTheApp().single()
            tap("calendar-remove:$made")
            tap("confirm")
            until { shown("calendar-start") }
            tap("calendar-start")
            until { shown("calendar-sync") }
            assertEquals(listOf(made), calendarsOfTheApp())
            dropTheCalendarOfTheApp()
            tap("calendar-sync")
            until { calendarsOfTheApp().size == 1 }
        } finally { dropTheCalendarOfTheApp() }
    }

    @Test fun aCalendarPickedBeforeIsLeftAsItIsAndItsTaskGoesToTheCalendarOfTheApp() = withCalendar { calendar ->
        val day = LocalDate.now().plusDays(2)
        val event = anEvent(calendar)
        val task = write(CAT)
        change("date", "id" to task, "field" to "due", "value" to "$day 15:00")
        change("date", "id" to task, "field" to "start", "value" to "$day 14:00")
        val links = app.getSharedPreferences("calendar", 0)
        links.edit().putString("$mine.$calendar.$event", task).commit()
        app.getSharedPreferences("agenda", 0).edit().putString(mine, JSONArray(listOf(json("calendar" to calendar, "spaces" to JSONArray(listOf("all")), "into" to "unfiled"))).toString()).commit()
        open("Sync", "calendar")
        tap("calendar-sync")
        until { calendarsOfTheApp().singleOrNull()?.let { events(app.contentResolver, it).singleOrNull()?.text("title") } == CAT }
        assertEquals(listOf(event), events(app.contentResolver, calendar).map { it.text("id") })
        assertEquals(listOf(task), calendarTasks().map { it.text("id") })
        assertFalse(links.all.keys.any { it.startsWith("$mine.$calendar.") })
    }

    private fun workspaceShown(name: String): String {
        val space = change("new_workspace").text("id")
        change("rename_workspace", "id" to space, "text" to name)
        on { window.go(Place("list", space)) }
        await("fab")
        return space
    }

    private fun idOf(title: String) = calendarTasks().firstOrNull { it.text("title") == title }?.text("id").orEmpty()

    private fun statusOf(id: String) = ask(screen("task", "id" to id)).obj("status").text("id")

    private fun writtenInTheList(title: String): String {
        tap("fab")
        type("title-input", title)
        tap("detail-close")
        until { idOf(title).isNotEmpty() && m.window.task.isEmpty() }
        val id = idOf(title)
        await("task:$id")
        return id
    }

    private fun openFromTheList(id: String) {
        waitForTheKeyboard(reach("task:$id"))
        ui.onAllNodes(hasAnyAncestor(hasTestTag("task:$id")) and SemanticsMatcher.keyIsDefined(SemanticsProperties.Text), true).onFirst().performClick()
        until { m.window.task == id }
        ready()
    }

    private fun deletedInTheList(id: String) {
        openFromTheList(id)
        tap("このタスクを削除")
        tap("confirm")
        until { m.window.task.isEmpty() }
    }

    @Test fun aTaskIsWrittenFinishedReopenedAndDeletedFromTheList() {
        workspaceShown("h3qd7m")
        val names = listOf("b6wt2k", "n5rj8c")
        val ids = names.map(::writtenInTheList)
        for ((name, id) in names.zip(ids)) {
            openFromTheList(id)
            for ((button, status) in listOf("完了にする" to "completed", "再開する" to "needs_action", "中止にする" to "cancelled", "再開する" to "needs_action")) {
                tap(button)
                until { statusOf(id) == status }
            }
            tap("このタスクを削除")
            tap("キャンセル")
            assertEquals(id, idOf(name))
            tap("このタスクを削除")
            tap("confirm")
            until { idOf(name).isEmpty() && m.window.task.isEmpty() && !shown("task:$id") }
            if (name == names.first()) {
                assertEquals(ids.last(), idOf(names.last()))
                assertTrue(shown("task:${ids.last()}"))
            }
        }
    }

    private fun commented(id: String, body: String) =
        ask(screen("task", "id" to id)).rows("timeline").firstOrNull { it.text("body") == body }?.text("id").orEmpty()

    private fun workspaceOf(id: String) = ask(native("edit", "kind" to "task", "id" to id)).obj("values").text("workspace")

    private fun entered(tag: String, text: String) {
        type(tag, text)
        ui.onNodeWithTag(tag).performImeAction()
        ready()
    }

    @Test fun thePartsOfATaskAreWrittenAndTwoTasksAreMovedAndDeleted() {
        val other = change("new_workspace").text("id")
        change("rename_workspace", "id" to other, "text" to "s6pj2w")
        workspaceShown("h3qd7m")
        val ids = listOf("b6wt2k", "n5rj8c").map(::writtenInTheList)
        val id = ids.first()
        fun task() = ask(screen("task", "id" to id))
        on { window.go(Place("list", "all")) }
        openFromTheList(id)
        type("composer", "w8kd3n")
        tap("comment-send")
        until { commented(id, "w8kd3n").isNotEmpty() }
        val comment = commented(id, "w8kd3n")
        tap("bubble:$comment")
        tap("編集")
        until { ui.onAllNodes(hasTestTag("composer") and hasText("w8kd3n")).fetchSemanticsNodes().isNotEmpty() }
        ui.onNode(hasTestTag("composer") and hasText("w8kd3n")).performTextReplacement("j2vc9t")
        ready()
        tap("edit-save")
        until { commented(id, "j2vc9t") == comment }
        tap("bubble:$comment")
        tap("削除")
        until { commented(id, "j2vc9t").isEmpty() }

        entered("subtask-input", "r4mz7q")
        until { task().obj("subtasks").rows("rows").firstOrNull()?.text("title") == "r4mz7q" }
        val sub = task().obj("subtasks").rows("rows").first().text("id")
        tap("subtask:$sub")
        until { m.window.task == sub }
        tap("detail-close")
        openFromTheList(id)

        entered("label-input", "k9tq4z")
        await("unlabel:k9tq4z")
        tap("unlabel:k9tq4z")
        until { !shown("unlabel:k9tq4z") }

        tap("URL を追加")
        entered("url-input", "https://q7xk2mvp.example/x2hv7c")
        until { task().rows("urls").isNotEmpty() }
        tap("unlink:${task().rows("urls").first().text("label")}")
        until { task().rows("urls").isEmpty() }
        tap("detail-close")

        for (one in ids) tap("pick:$one")
        tap("移動")
        tap("place:$other")
        until { ids.all { workspaceOf(it) == other } && m.window.picked.isEmpty() }
        for (one in ids) tap("pick:$one")
        tap("削除")
        tap("confirm")
        until { idOf("b6wt2k").isEmpty() && idOf("n5rj8c").isEmpty() && m.window.picked.isEmpty() }
    }

    @Test fun theCalendarAndTheTasksFollowEachOtherWithoutTheSyncButton() = withCalendar("malakt-mahoz") { calendar ->
        val resolver = app.contentResolver
        val space = workspaceShown("h3qd7m")
        open("Sync", "calendar")
        tap("calendar-start")
        until { shown("calendar-sync") }
        await("calendar-list:$calendar")
        tap("calendar-space:$calendar")
        tap("pick:all")
        tap("pick:$space")
        tap("dialog-close")
        tap("calendar-into:$calendar")
        tap("pick:$space")
        tap("dialog-close")
        until { app.getSharedPreferences("calendar", 0).contains("armed.$mine.$calendar") }
        val day = LocalDate.now().plusDays(2)
        fun made(title: String) = writeEvent(resolver, calendar, json("title" to title, "description" to "", "start" to "$day 14:00", "due" to "$day 15:00"), "")
        fun titles() = events(resolver, calendar).map { it.text("title") }
        val event = made("b6wt2k")
        until { idOf("b6wt2k").isNotEmpty() }
        val task = idOf("b6wt2k")
        openFromTheList(task)
        tap("detail-title")
        type("title-input", "n5rj8c")
        tap("detail-close")
        until { titles() == listOf("n5rj8c") }
        resolver.delete(Uri.withAppendedPath(Events.CONTENT_URI, event), null, null)
        until { idOf("n5rj8c").isEmpty() }
        made("d9xk4v")
        until { idOf("d9xk4v").isNotEmpty() }
        deletedInTheList(idOf("d9xk4v"))
        until { titles().isEmpty() }
    }

    @Test fun aPairingLeftHeldFollowsAndKeepsItsTaskWhenTheWorkspacesArePickedAgain() = withCalendar("malakt-mahoz") { calendar ->
        val space = workspaceShown("h3qd7m")
        val links = app.getSharedPreferences("calendar", 0)
        val held = "held.$mine.$calendar"
        val armed = "armed.$mine.$calendar"
        app.getSharedPreferences("agenda", 0).edit().putString(mine, JSONArray(listOf(json("calendar" to calendar, "spaces" to JSONArray(listOf(space)), "into" to space))).toString()).commit()
        links.edit().putBoolean(held, true).commit()
        on { Agenda(this, app).close() }
        assertFalse(links.contains(held))
        anEvent(calendar)
        on { agenda.soon() }
        until { idOf(CAT).isNotEmpty() && links.contains(armed) }
        val task = idOf(CAT)
        open("Sync", "calendar")
        fun toggled() {
            tap("calendar-space:$calendar")
            tap("pick:$space")
            tap("dialog-close")
        }
        toggled()
        until { !links.contains(armed) }
        val event = events(app.contentResolver, calendar).single().text("id")
        app.contentResolver.delete(Uri.withAppendedPath(Events.CONTENT_URI, event), null, null)
        toggled()
        tap("calendar-sync")
        until { links.contains(armed) }
        assertEquals(task, idOf(CAT))
    }

    private fun chatted(bot: String, text: String) {
        type("message", text)
        tap("送信")
        until { !m.talk(bot).running && m.talk(bot).history.any { it.text("text") == text } && m.talk(bot).history.last().text("text") == CAT }
    }

    @Test fun chatsAreDeletedFromTheList() {
        val bot = namedBot()
        answering("cat")
        on { openChat(bot) }
        chatted(bot, "w8kd3n")
        val older = m.talk(bot).id
        tap("新しいチャット")
        until { m.talk(bot).id != older && m.talk(bot).history.isEmpty() }
        chatted(bot, "x6dn3q")
        val newer = m.talk(bot).id
        assertTrue(newer != older)
        tap("会話の一覧")
        tap("chat-delete:$older")
        tap("キャンセル")
        await("chat:$older")
        tap("chat-delete:$older")
        tap("confirm")
        until { !shown("chat:$older") && shown("chat:$newer") }
        assertEquals(newer, m.talk(bot).id)
        tap("chat-delete:$newer")
        tap("confirm")
        until { !shown("chat:$newer") && m.talk(bot).id != newer && m.talk(bot).history.isEmpty() }
    }

    private fun prop(task: String, name: String) = ask(screen("task", "id" to task)).rows("props").first { it.text("id") == name }

    private fun chip(label: String) {
        ready()
        ui.onNode(hasText(label) and isSelectable()).performClick()
        ready()
    }

    @Test fun twoTasksGetADueDateALabelAndAPersonTogether() {
        val person = change("make", "kind" to "person", "workspace" to null).text("id")
        change("put", "kind" to "person", "id" to person, "key" to "name", "value" to "w8dk3r")
        workspaceShown("h3qd7m")
        val ids = listOf("b6wt2k", "n5rj8c").map(::writtenInTheList)
        on { window.go(Place("list", "all")) }
        await("task:${ids.first()}")
        for (id in ids) tap("pick:$id")
        val day = LocalDate.now().toString()
        fun dues() = ids.map { ask(native("edit", "kind" to "task", "id" to it)).obj("values").text("due").take(10) }
        tap("期限")
        tap("day:$day")
        tap("変更する")
        until { dues() == listOf(day, day) }
        tap("期限")
        tap("期限なしにする")
        until { dues() == listOf("", "") }

        fun labeled(expected: Boolean) = ids.all { prop(it, "labels").toString().contains("t4hz9w") == expected }
        fun label() {
            ui.onNode(hasTestTag("ラベル") and hasSetTextAction()).performTextReplacement("t4hz9w")
            ready()
        }
        tap("ラベル")
        label()
        tap("変更する")
        until { labeled(true) }
        tap("ラベル")
        chip("外す")
        label()
        tap("変更する")
        until { labeled(false) }

        fun assigned(expected: Boolean) = ids.all { id -> prop(id, "people").rows("people").any { it.text("id") == person } == expected }
        tap("担当")
        chip("w8dk3r")
        tap("変更する")
        until { assigned(true) }
        tap("担当")
        chip("外す")
        chip("w8dk3r")
        tap("変更する")
        until { assigned(false) }
        tap("選択を解除")
        until { m.window.picked.isEmpty() }
    }

    @Test fun aCommentIsPinnedAndAReviewIsResolvedAndOpenedAgain() {
        workspaceShown("h3qd7m")
        val id = writtenInTheList("b6wt2k")
        openFromTheList(id)
        type("composer", "w8kd3n")
        tap("comment-send")
        until { commented(id, "w8kd3n").isNotEmpty() }
        val comment = commented(id, "w8kd3n")
        fun pins() = ask(screen("task", "id" to id)).rows("pinned").map { it.text("id") }
        tap("bubble:$comment")
        tap("ピン留め")
        until { pins() == listOf(comment) }
        tap("bubble:$comment")
        tap("ピン留めを外す")
        until { pins().isEmpty() }

        fun review() = ask(screen("task", "id" to id)).rows("timeline").firstOrNull { it.text("kind") == "thread" && it.obj("comment").text("body") == "j2vc9t" }
        type("composer", "j2vc9t")
        tap("レビューとしてコメント")
        until { review() != null }
        val thread = review()!!.text("id")
        tap("resolve:$thread")
        until { review()?.optBoolean("resolved") == true }
        tap("resolve:$thread")
        until { review()?.optBoolean("resolved") == false }
    }

    @Test fun theTasksExportedToAFileComeBackFromIt() {
        workspaceShown("h3qd7m")
        val names = listOf("b6wt2k", "n5rj8c")
        val ids = names.map(::writtenInTheList)
        change("comment", "id" to ids.first(), "body" to "w8kd3n")
        val file = File(app.cacheDir, "x2hv7c.zip").apply { delete() }
        on { export(Uri.fromFile(file), edit("export")) }
        until { file.length() > 0 && m.working == 0 }
        for (id in ids) deletedInTheList(id)
        until { names.all { idOf(it).isEmpty() } }
        on { importTasks(Uri.fromFile(file), "all") }
        until { ids.all { shown("task:$it") } }
        assertEquals(ids, names.map(::idOf))
        assertTrue(commented(ids.first(), "w8kd3n").isNotEmpty())
        file.delete()
    }

    private fun linkedToAWorkspace(calendar: String) {
        val space = workspaceShown("h3qd7m")
        open("Sync", "calendar")
        tap("calendar-start")
        until { shown("calendar-sync") }
        await("calendar-list:$calendar")
        tap("calendar-space:$calendar")
        tap("pick:all")
        tap("pick:$space")
        tap("dialog-close")
        tap("calendar-into:$calendar")
        tap("pick:$space")
        tap("dialog-close")
        until { app.getSharedPreferences("calendar", 0).contains("armed.$mine.$calendar") }
    }

    @Test fun newTasksBecomeEventsAndARenamedEventRenamesItsTask() = withCalendar("malakt-mahoz") { calendar ->
        val resolver = app.contentResolver
        fun titles() = events(resolver, calendar).map { it.text("title") }.sorted()
        linkedToAWorkspace(calendar)
        val day = LocalDate.now().plusDays(2)
        val names = listOf("p7hx3m", "q2vd9k")
        val ids = names.map(::writtenInTheList)
        for (id in ids) {
            change("date", "id" to id, "field" to "due", "value" to "$day 15:00")
            change("date", "id" to id, "field" to "start", "value" to "$day 14:00")
        }
        until { titles() == names }
        val event = events(resolver, calendar).single { it.text("title") == names.last() }.text("id")
        resolver.update(Uri.withAppendedPath(Events.CONTENT_URI, event), ContentValues().apply { put(Events.TITLE, "t5nb8r") }, null, null)
        until { idOf("t5nb8r") == ids.last() }
        assertEquals(ids.first(), idOf(names.first()))
        assertEquals(listOf(names.first(), "t5nb8r"), titles())
    }

    @Test fun anEventMadeWhileTheAppIsLockedBecomesATaskWhenItIsOpenedAgain() = withCalendar("malakt-mahoz") { calendar ->
        linkedToAWorkspace(calendar)
        on {
            authentication = mine to true
            verified(true)
        }
        on { lock() }
        anEvent(calendar)
        Thread.sleep(2_000)
        unlock()
        until { idOf(CAT).isNotEmpty() }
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
        assertFalse(promoted())
        hidePromo(false)
        assertTrue(promoted())
        tap("ai-promo-local")
        until { Seat(m).served().id == "local" }
        tap("ai-promo-open")
        until { m.window.place.kind == "bot" && Seat(m).served().id == "local" }
        until { m.talk(m.base.text("mainBotId")).seat.served().id == "local" }
    }

    @Test fun theNamesOfTheThemesAreWholeAtTheLargestText() {
        change("put", "kind" to "settings", "id" to "", "key" to "TextZoom", "value" to "200")
        on { offerLook() }
        await("theme:midnight")
        shownWhole("ダークフォレスト")
    }

    @Test fun theHeadingOfTheDueTasksIsWholeAtTheLargestText() {
        change("put", "kind" to "settings", "id" to "", "key" to "TextZoom", "value" to "200")
        on { window.go(Place("home")) }
        await("home")
        shownWhole("期限が近いタスク")
    }

    @Test fun theFirstLookAppliesAThemeAtOnce() {
        on { offerLook() }
        await("theme:midnight")
        assertFalse(shown("theme-save"))
        ui.onNodeWithTag("first-look-done").assertIsDisplayed()
        val (first, beside) = listOf("theme:standard", "theme:sky").map { ui.onNodeWithTag(it).fetchSemanticsNode().boundsInRoot }
        assertEquals(first.top, beside.top, 1f)
        assertEquals(first.width, beside.width, 1f)
        assertTrue(beside.left >= first.right)
        capture("first-look")
        tap("theme:midnight")
        until { Look.dark }
        assertTrue(shown("first-look-done"))
        tap("first-look-done")
        until { m.layers.stack.isEmpty() }
        on { showLook() }
        assertTrue(m.layers.stack.isEmpty())
    }

    @Test fun theTutorialCardStartsTheHintsAndTheMenuStartsThemAgain() {
        on { tutorialOffered = true }
        await("tutorial-start")
        tap("tutorial-start")
        await("tutorial-add")
        assertFalse(shown("tutorial-card"))
        tap("tutorial-hint-close")
        until { !m.tutorial.optBoolean("on") }
        on { startTutorial() }
        await("tutorial-add")
    }

    @Test fun theFirstLookFollowsTheAiPromo() {
        on { dressing = true }
        assertTrue(promoted())
        assertFalse(shown("first-look-done"))
        tap("ai-promo-cancel")
        await("first-look-done")
        tap("first-look-done")
        until { m.layers.stack.isEmpty() }
    }

    @Test fun theAiPromoOffersTheAgentsOfThePc() {
        knowPc()
        assertTrue(promoted())
        await("ai-promo-acp-claude")
        until { Seat(m).served().id == "acp-codex" }
        fun top(id: String) = ui.onNodeWithTag("ai-promo-$id").fetchSemanticsNode().boundsInRoot.top
        assertTrue(top("acp-codex") < top("acp-claude") && top("acp-claude") < top("local"))
        capture("ai-promo-agents")
        tap("ai-promo-acp-claude")
        until { Seat(m).served().id == "acp-claude" }
        tap("ai-promo-open")
        until { m.window.place.kind == "bot" && m.talk(m.base.text("mainBotId")).seat.served().id == "acp-claude" }
    }

    private fun hidePromo(on: Boolean) {
        change("hide_ai_promo", "on" to on)
        until { m.base.optBoolean("aiPromoHidden") == on }
    }
}
