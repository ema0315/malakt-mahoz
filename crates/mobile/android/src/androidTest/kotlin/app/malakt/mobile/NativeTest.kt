package app.malakt.mobile

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.lifecycle.ViewModelProvider
import android.graphics.Bitmap
import androidx.test.platform.app.InstrumentationRegistry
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

    private fun capture(index: Int) {
        ready()
        val screenshot=InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()
        ui.activity.openFileOutput("screen-$index.png",0).use {
            assertTrue(screenshot.compress(Bitmap.CompressFormat.PNG,100,it))
        }
        screenshot.recycle()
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
        ui.runOnIdle {
            val model = ViewModelProvider(ui.activity)[Mobile::class.java]
            val workspace = model.workspace
            model.workspace = "unfiled"
            model.refresh()
            model.workspace = workspace
            model.refresh()
        }
        ready()
        capture(1)
        tap("complete")
        ui.activityRule.scenario.recreate()
        ready()
        ui.onNodeWithTag("complete").assertIsOn()
        tap("bots")
        tap("add")
        ui.onNodeWithTag("input-instructions").performTextInput("名前はまだ無い。")
        save("name","h6zm9r")
        capture(2)
        ui.onAllNodesWithText("新しい会話").onFirst().performClick()
        ready()
        ui.onNodeWithText("送信").assertExists()
        ui.onNodeWithText("閉じる").performClick()
        ready()
        tap("sync")
        ui.onNodeWithText("ワークスペースとタスク").performClick()
        ui.onNodeWithText("bot のみ").performClick()
        tap("sync")
        ui.onNodeWithText("bot のみ").assertExists()
        ui.onNodeWithTag("add").assertDoesNotExist()
        capture(3)
        tap("more")
        capture(4)
        tap("settings")
        capture(5)
        ui.onNodeWithText("保存").performClick()
        ready()
        ui.onNodeWithText("統計").performClick()
        ready()
        ui.onNodeWithText("閉じる").performClick()
        ready()
        ui.onNodeWithText("アーティファクト").performScrollTo().performClick()
        ready()
        ui.onNodeWithText("アーティファクトを追加").performClick()
        ready()
        ui.onNodeWithTag("input-title").performTextInput("名前はまだ無い。")
        ui.onNodeWithTag("input-body").performScrollTo().performTextInput("# 吾輩は猫である。")
        ui.onNodeWithText("保存").performClick()
        ready()
        ui.onNodeWithText("名前はまだ無い。").performClick()
        ready()
        capture(6)
        ui.onNodeWithTag("preview").performScrollTo().performClick()
        ready()
        ui.runOnIdle {
            val model = ViewModelProvider(ui.activity)[Mobile::class.java]
            assertTrue(model.preview?.text("html")?.contains("<h1>吾輩は猫である。</h1>")==true)
        }
        ui.onNodeWithText("プレビューを閉じる").assertExists()
        Thread.sleep(1200)
        capture(7)
        ui.onNodeWithText("プレビューを閉じる").performClick()
        ready()
        ui.onNodeWithText("閉じる").performClick()
        ready()
        ui.onNodeWithContentDescription("戻る").performClick()
        ready()
        tap("tasks")
        ui.onNodeWithTag("complete").assertIsOn()
        ui.runOnIdle { assertEquals("",ViewModelProvider(ui.activity)[Mobile::class.java].error) }
    }
}
