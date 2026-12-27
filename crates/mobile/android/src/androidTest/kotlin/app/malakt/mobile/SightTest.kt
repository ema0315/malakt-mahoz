package app.malakt.mobile

import androidx.compose.ui.geometry.Rect
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized

private val PAGES = listOf("Language", "Appearance", "General", "Tasks", "Workspaces", "Ai", "Notices", "People", "Sync", "Security", "Keys", "Plugins")
private val PLAIN = listOf("home", "browser", "timer", "pomodoro")
private val SIGHTS = PLAIN + listOf("tasks", "detail", "notices", "stats", "history", "profiles")

@RunWith(Parameterized::class)
open class SightTest(private val name: String) : Screens() {
    companion object {
        @JvmStatic @Parameterized.Parameters(name = "{0}") fun all() = SIGHTS + SIGHTS.map { "dark-$it" } + PAGES.map { "settings-$it" }
    }

    @Test fun opens() {
        val page = name.substringAfter("settings-", "")
        if (page.isEmpty()) placeOpens() else pageOpens(page)
        capture(name)
    }

    private fun pageOpens(page: String) {
        on { settings() }
        assertEquals(PAGES, ask(screen("settings", "q" to "")).rows("pages").map { it.text("id") })
        tap("page-nav:$page")
    }

    private fun placeOpens() {
        val task = write(CAT)
        write(NAMELESS)
        change("status", "id" to task, "status" to "in_process")
        change("comment", "id" to task, "body" to NAMELESS)
        change("theme", "value" to if (name.startsWith("dark-")) "dark" else "light")
        when (val sight = name.removePrefix("dark-")) {
            in PLAIN -> on { window.go(Place(sight)) }
            else -> on { window.go(Place("list", "all")) }
        }
        when (name.removePrefix("dark-")) {
            "detail" -> on { window.task = task }
            "notices" -> on { notices() }
            "stats" -> on { stats("all") }
            "history" -> on { history(task) }
            "profiles" -> on { profileMenu(Rect(500f, 40f, 700f, 90f)) }
        }
    }
}
