package io.github.stroblme.accent

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files

/** A book's page reaches only the pictures in its own folder of the cache. */
class BookTest {
    @Test
    fun `a book's picture is found in its cache folder and nowhere outside it`() {
        val folder = Files.createTempDirectory("book").toFile()
        val picture = folder.resolve("War and Peace/img.png").canonicalFile
        assertEquals(picture, bookPicture("Books/War and Peace.epub", folder.path, "Books/War and Peace/img.png"))
        assertEquals(picture, bookPicture("War and Peace.epub", folder.path, "War and Peace/img.png"))
        // Resolved from another folder than the book's, or climbing out of its own.
        assertNull(bookPicture("Books/War and Peace.epub", folder.path, "Other/img.png"))
        assertNull(bookPicture("Books/a.epub", folder.path, "Books/../../etc/passwd"))
        assertNull(bookPicture("Books/a.epub", folder.path, "Books/.."))
        folder.deleteRecursively()
    }

    /** No file of the vault, so a sweep, a switch and the next start see the book instead. */
    @Test
    fun `a book's picture in front stands for the book where it was read`() {
        val back = Back.File("Books/a.epub", scroll = 420)
        val image = OpenImage("Books/a/fig.png", "/cache/a/fig.png", animated = false, book = "Books/a.epub", back = back)
        val reading = VaultState(doc = Open("Books/a.epub", book = "/cache"))
        val state = reading.opened(image, Arrival.Here, back)
        assertEquals(image, state.doc)
        assertEquals(emptyList<Tab>(), state.tabs)
        assertEquals(Tab("Books/a.epub", scroll = 420), state.frontTab(back))
        assertFalse(state.frontGone(setOf("Books/a/fig.png"), ""))
        assertTrue(state.frontGone(setOf("Books/a.epub"), ""))
    }
}
