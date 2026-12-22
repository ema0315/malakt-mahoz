package app.malakt.mobile

import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.Clipboard
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalTextToolbar
import androidx.compose.ui.platform.TextToolbar

class Picked {
    private var copy: (() -> Unit)? = null
    private var taken: String? = null
    private var taking = false

    fun text(): String {
        taken = null
        taking = true
        copy?.invoke()
        taking = false
        return taken.orEmpty().trim()
    }

    private inner class Bar(private val under: TextToolbar) : TextToolbar {
        override val status get() = under.status

        override fun hide() = under.hide()

        override fun showMenu(
            rect: Rect,
            onCopyRequested: (() -> Unit)?,
            onPasteRequested: (() -> Unit)?,
            onCutRequested: (() -> Unit)?,
            onSelectAllRequested: (() -> Unit)?,
        ) {
            copy = onCopyRequested
            under.showMenu(rect, onCopyRequested, onPasteRequested, onCutRequested, onSelectAllRequested)
        }
    }

    private inner class Board(private val under: Clipboard) : Clipboard {
        override val nativeClipboard get() = under.nativeClipboard

        override suspend fun getClipEntry() = under.getClipEntry()

        override suspend fun setClipEntry(clipEntry: ClipEntry?) {
            if (taking) taken = clipEntry?.clipData?.getItemAt(0)?.text?.toString() else under.setClipEntry(clipEntry)
        }
    }

    @Composable
    fun Around(content: @Composable () -> Unit) {
        val bar = LocalTextToolbar.current
        val board = LocalClipboard.current
        CompositionLocalProvider(
            LocalTextToolbar provides remember(bar) { Bar(bar) },
            LocalClipboard provides remember(board) { Board(board) },
        ) { SelectionContainer(content = content) }
    }
}
