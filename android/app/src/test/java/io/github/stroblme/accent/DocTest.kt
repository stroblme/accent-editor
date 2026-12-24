package io.github.stroblme.accent

import io.github.stroblme.accent.ffi.Compacted
import io.github.stroblme.accent.ui.compacted
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** One document is in front at a time ([VaultState.doc]), and what acts on it reaches only it. */
class DocTest {
    private val pdf = OpenPdf("Papers/paper.pdf", "/v/Papers/paper.pdf", PdfPlace(4, zoom = 2f))

    @Test
    fun `closing what was reached from a PDF returns to the PDF where it was`() {
        val note = VaultState(doc = Open("Notes/a.md", back = Back.Pdf(pdf)))
        assertEquals(pdf, note.closed().doc)

        val other = OpenPdf("Papers/other.pdf", "/v/Papers/other.pdf", back = Back.Pdf(pdf))
        assertEquals("by a link into another PDF", pdf, VaultState(doc = other).closed().doc)

        assertNull("opened any other way", VaultState(doc = Open("Notes/a.md")).closed().doc)
        assertNull("the PDF itself", VaultState(doc = pdf).closed().doc)
    }

    @Test
    fun `find and print reach the document in front and nothing else`() {
        val image = VaultState(doc = OpenImage("fig.png", "/v/fig.png", animated = false))
        assertEquals(image, image.finding(true))
        assertEquals(image, image.printing(true))
        assertEquals(image, image.compacting(true))

        val paper = VaultState(doc = pdf)
        assertTrue((paper.finding(true).doc as OpenPdf).finding)
        assertTrue((paper.printing(true).doc as OpenPdf).printing)
        assertTrue((paper.compacting(true).doc as OpenPdf).compacting)

        val note = VaultState(doc = Open("Notes/a.md"))
        assertTrue(note.finding(true).note!!.finding)
        assertTrue(note.printing(true).note!!.printing)
        assertEquals("a note is not compacted", note, note.compacting(true))
    }

    @Test
    fun `compacting says what it came to in the desktop's words`() {
        fun said(to: Compacted) = compacted("a.pdf", to) { "$it B" }
        assertEquals("Compacted a.pdf from 300 B to 20 B", said(Compacted.Smaller(300uL, 20uL)))
        assertEquals("a.pdf has nothing to drop", said(Compacted.Unchanged))
        assertEquals("a.pdf is signed, and compacting it would break its signatures", said(Compacted.Signed))
    }
}
