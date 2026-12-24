package io.github.stroblme.accent

import io.github.stroblme.accent.ffi.Added
import io.github.stroblme.accent.ffi.To
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

/** What an intent's extras are taken as, with the extras Chrome, Photos and Files send. */
class ShareTest {
    @Test
    fun `a page is its address and title, and a file is its provider's address`() {
        val page = shareOf("https://example.org/", "Example Domain", emptyList())
        assertEquals(Share("https://example.org/", "Example Domain", emptyList(), 0), page)
        val photo = "content://com.google.android.apps.photos.contentprovider/0/1/content"
        assertEquals(Share("", "", listOf(photo), 0), shareOf(null, null, listOf(photo)))
        // A caption stands beside its picture.
        assertEquals(Share("Look", "", listOf(photo), 0), shareOf("Look", null, listOf(photo)))
        assertEquals(Share("", "", emptyList(), 0), shareOf(null, null, emptyList()))
    }

    /** Accent reads every file, its own data among them, which the sender may not. */
    @Test
    fun `a file named by its path is refused`() {
        val own = "file:///data/data/io.github.stroblme.accent/shared_prefs/recents.xml"
        val provided = "content://p/1"
        assertEquals(Share("", "", listOf(provided), 2), shareOf(null, null, listOf(own, provided, "/sdcard/a.pdf")))
    }

    @Test
    fun `a HEIC picture is named as the JPEG it becomes`() {
        assertEquals("IMG_1.jpg", jpegName("IMG_1.HEIC", "image/heic"))
        assertEquals("IMG.1.jpg", jpegName("IMG.1.heif", "image/*"))
        assertEquals("", jpegName("", "image/heif"))
        assertNull(jpegName("a.jpg", "image/jpeg"))
        assertNull(jpegName("heic.png", "image/png"))
    }

    @Test
    fun `a file past the limit is not copied whole`() {
        val out = ByteArrayOutputStream()
        val file = { ByteArrayInputStream(ByteArray(100_000)) }
        assertThrows(IOException::class.java) { runBlocking { file().copyCancellably(out, 50_000) } }
        assert(out.size() <= 50_000)
        out.reset()
        runBlocking { file().copyCancellably(out, 100_000) }
        assertEquals(100_000, out.size())
    }

    @Test
    fun `the message says where it went`() {
        val day = To.Day("Templates/Daily.md")
        assertEquals("Added to Daily/a.md", said(Added("Daily/a.md", false, emptyList()), day, 2))
        assertEquals("Already in Daily/a.md", said(Added("Daily/a.md", true, emptyList()), day, 0))
        assertEquals("Added as Hello.md", said(Added("Hello.md", false, emptyList()), To.Note, 0))
        assertEquals("Added as a.jpg and 2 files more", said(Added("a.jpg", false, emptyList()), To.Files, 3))
        assertEquals("Already there as a.jpg", said(Added("a.jpg", true, emptyList()), To.Files, 1))
    }
}
