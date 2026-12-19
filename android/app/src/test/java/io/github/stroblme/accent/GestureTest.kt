package io.github.stroblme.accent

import io.github.stroblme.accent.ui.dragZoom
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** One-finger zoom's drag-to-scale mapping; the double tap itself needs a device. */
class GestureTest {
    /** Down zooms in and up out, and a drag down and back leaves the zoom where it was. */
    @Test
    fun `a drag down zooms in, the same drag up undoes it`() {
        assertEquals(1f, dragZoom(0f, doubling = 250f))
        assertEquals(2f, dragZoom(250f, doubling = 250f), 1e-6f)
        assertEquals(0.5f, dragZoom(-250f, doubling = 250f), 1e-6f)
        assertTrue(dragZoom(10f, doubling = 250f) > 1f)
        assertEquals(1f, dragZoom(80f, doubling = 250f) * dragZoom(-80f, doubling = 250f), 1e-6f)
    }

    /** Steps multiply to the zoom of the whole drag, so the event rate does not change the zoom. */
    @Test
    fun `a drag zooms by its length however it is cut into moves`() {
        val steps = listOf(3f, 17f, 40f, 0f, 60f).fold(1f) { zoom, dy -> zoom * dragZoom(dy, 250f) }
        assertEquals(dragZoom(120f, 250f), steps, 1e-5f)
    }
}
