package app.malakt.mobile

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.lifecycle.ViewModelProvider
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test

class NativeTest {
    @get:Rule val ui = createAndroidComposeRule<Main>()

    private fun ready() {
        ui.waitForIdle()
        ui.waitUntil(15000) { !ViewModelProvider(ui.activity)[Mobile::class.java].busy }
        ui.waitForIdle()
    }

    private fun tap(tag: String) {
        ready()
        ui.onNodeWithTag(tag).performClick()
        ready()
    }

    private fun save(key: String, text: String) {
        ui.onNodeWithTag("input-$key").performTextInput(text)
        ui.onNodeWithText("保存").performClick()
        ready()
        ui.onNodeWithText(text,substring=true).assertExists()
    }

    @Test fun editAndRestore() {
        ready()
        ui.onNodeWithText("＋ ワークスペース").performScrollTo().performClick()
        ready()
        save("name","q8ab5n")
        tap("add")
        save("title","吾輩は猫である。")
        tap("complete")
        ui.activityRule.scenario.recreate()
        ready()
        ui.onNodeWithTag("complete").assertIsOn()
        tap("bots")
        tap("add")
        ui.onNodeWithTag("input-instructions").performTextInput("名前はまだ無い。")
        save("name","h6zm9r")
        tap("sync")
        ui.onNodeWithText("ワークスペースとタスク").performClick()
        ui.onNodeWithText("bot のみ").performClick()
        tap("sync")
        ui.onNodeWithText("bot のみ").assertExists()
        ui.onNodeWithTag("add").assertDoesNotExist()
        tap("more")
        tap("settings")
        ui.onNodeWithText("保存").performClick()
        ready()
        tap("tasks")
        ui.onNodeWithTag("complete").assertIsOn()
        ui.runOnIdle { assertEquals("",ViewModelProvider(ui.activity)[Mobile::class.java].error) }
    }
}
