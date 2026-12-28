package io.github.stroblme.accent

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ReloadTest {
    /**
     * Coalesce requests during a name load into one follow-up load, including ignored folders if requested.
     */
    @Test
    fun `a load asked for again while it runs runs once more after it`() {
        val reload = Reload()
        assertEquals(true, reload.ask(walk = true))
        assertEquals(false, reload.ask(walk = false))
        assertEquals(false, reload.ask(walk = true))
        assertEquals(false, reload.ask(walk = false))
        assertEquals(true, reload.next())
        assertNull(reload.next())
        // Idle again: the next asking starts at once, and alone it is followed by nothing.
        assertEquals(true, reload.ask(walk = false))
        assertNull(reload.next())
    }
}
