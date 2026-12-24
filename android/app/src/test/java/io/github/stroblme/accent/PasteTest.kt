package io.github.stroblme.accent

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.ui.text.TextRange
import io.github.stroblme.accent.ui.pasteOver
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** A paste writes what the core makes of it over the selection, or is left to the field. */
class PasteTest {
    @Test
    fun `a link goes over the selection as one undo step`() {
        val buffer = TextFieldState("a x c", initialSelection = TextRange(3, 2))
        val pasted = buffer.pasteOver { text, over -> "[${text.substring(over.min, over.max)}](https://a.org)" }
        assertTrue(pasted)
        assertEquals("a [x](https://a.org) c", buffer.text.toString())
        assertEquals(TextRange(20), buffer.selection)
        buffer.undoState.undo()
        assertEquals("a x c", buffer.text.toString())
        assertFalse(buffer.undoState.canUndo)
    }

    @Test
    fun `any other paste is left to the field`() {
        val buffer = TextFieldState("a x c")
        assertFalse(buffer.pasteOver { _, _ -> null })
        assertEquals("a x c", buffer.text.toString())
        assertFalse(buffer.undoState.canUndo)
    }
}
