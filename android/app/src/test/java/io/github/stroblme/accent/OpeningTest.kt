package io.github.stroblme.accent

import io.github.stroblme.accent.ffi.FileKind
import io.github.stroblme.accent.ffi.FileRow
import io.github.stroblme.accent.ffi.Phase
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * During vault opening, [VaultState.waitsFor] ignores results from a superseded pick, and Browse is
 * offered once the index has something in it.
 */
class OpeningTest {
    @Test
    fun `a pick waits for its own vault`() {
        assertTrue(VaultState(root = "/sdcard/Notes", opening = true).waitsFor("/sdcard/Notes"))
    }

    @Test
    fun `a vault nobody waits for any more is let go`() {
        assertFalse("closed: back on the picker", VaultState().waitsFor("/sdcard/Notes"))
        assertFalse(
            "another vault picked since",
            VaultState(root = "/sdcard/Other", opening = true).waitsFor("/sdcard/Notes"),
        )
        assertFalse(
            "picked twice, and the first answer already taken",
            VaultState(root = "/sdcard/Notes", indexing = true).waitsFor("/sdcard/Notes"),
        )
    }

    /** What a sync wrote behind a running walk is found by one more, however often it was asked. */
    @Test
    fun `a walk asked for while one runs follows it once`() {
        val walking = VaultState(root = "/v").asked()
        assertTrue(walking.indexing)
        assertFalse(walking.again)
        val returned = walking.asked().asked()
        val next = returned.walked(stopped = false)
        assertTrue("the one asked for meanwhile", next.indexing)
        assertFalse(next.walked(stopped = false).indexing)
        val stopped = returned.walked(stopped = true)
        assertFalse("a stop is for both", stopped.indexing || stopped.again)
        assertEquals("a paused vault is not asked", stopped, stopped.asked())
    }

    /** An index an earlier walk left is browsed at once; rows off the disk alone are none. */
    @Test
    fun `a vault is ready once the index lists a file, before its walk reads one`() {
        fun row(id: Long) =
            "" to listOf(FileRow(id, "Notes", FileKind.DIR, null, 0, 0, false, false, false))
        val opened =
            VaultState(root = "/sdcard/Notes", indexing = true, scanned = 40, phase = Phase.SCAN)
        assertFalse("nothing indexed yet", opened.listed(listOf(row(id = 0))).ready)
        val ready = opened.listed(listOf(row(id = 1)))
        assertTrue(ready.ready)
        assertEquals("files found are not files read", 0L, ready.scanned)
        assertEquals(setOf(""), ready.children.keys)
        assertTrue("a rescan keeps it", ready.listed(emptyList()).ready)
    }
}
