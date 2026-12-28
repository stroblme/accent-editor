package io.github.stroblme.accent

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import io.github.stroblme.accent.ffi.GraphNode
import io.github.stroblme.accent.ffi.GraphPaint
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Where a graph is on screen, what a finger finds in it, and which names it has room for. */
class GraphTest {
    private val screen = Size(400f, 800f)

    /** Notes `0.md`, `1.md`, … at [places], joined by [links]. */
    private fun scene(places: List<Offset>, links: List<Pair<Int, Int>> = emptyList()): GraphScene {
        val nodes = places.indices.map { GraphNode("$it.md", GraphPaint.Ink, 10f) }
        val ends = links.flatMap { listOf(it.first, it.second) }.toIntArray()
        return GraphScene(GraphNodes(nodes, ends), places.flatMap { listOf(it.x, it.y) }.toFloatArray())
    }

    @Test
    fun `a zoom keeps the point under the fingers`() {
        val camera = Camera(30f, -20f, 2f)
        val at = Offset(120f, 700f)
        val held = camera.world(at, screen)
        val zoomed = camera.zoomed(5f, at, screen)
        assertEquals(5f, zoomed.zoom)
        assertEquals(held.x, zoomed.world(at, screen).x, 0.01f)
        assertEquals(held.y, zoomed.world(at, screen).y, 0.01f)
        assertEquals(at.x, zoomed.screen(held, screen).x, 0.01f)
    }

    @Test
    fun `a fit shows every node and never enlarges`() {
        val wide = scene(listOf(Offset(-1000f, 0f), Offset(3000f, 100f)))
        val fit = wide.fit(screen, Offset(50f, 100f), most = 2f)
        assertEquals(Offset(50f, 396.25f), fit.screen(wide.at(0), screen))
        assertEquals(Offset(350f, 403.75f), fit.screen(wide.at(1), screen))
        assertEquals(2f, scene(listOf(Offset(7f, 7f))).fit(screen, Offset(50f, 100f), most = 2f).zoom)
    }

    @Test
    fun `a finger finds the nearest node within its reach`() {
        val scene = scene(listOf(Offset(0f, 0f), Offset(100f, 0f)))
        assertEquals(0, scene.hit(Offset(40f, 0f), reach = 60f))
        assertEquals(1, scene.hit(Offset(60f, 0f), reach = 60f))
        assertNull(scene.hit(Offset(50f, 0f), reach = 20f))
    }

    @Test
    fun `links and neighbours come from the numbers the core sends`() {
        val scene = scene(listOf(Offset.Zero, Offset(1f, 0f), Offset(2f, 0f)), listOf(0 to 1, 1 to 2))
        assertEquals(listOf(1, 0, 2), scene.nodes.ranked.toList())
        assertEquals(setOf(0, 2), scene.nodes.near(1))
        assertEquals(2, scene.nodes.indexOf("2.md"))
        assertNull(scene.nodes.indexOf("gone.md"))
    }

    @Test
    fun `names keep clear of one another and of the discs, the lit ones first`() {
        val lettering = Lettering(gap = 3f, height = 20f, least = 4f, guess = { 8f * it.length }) {
            it to 8f * it.length
        }
        val everything = Rect(-1000f, -1000f, 1000f, 1000f)
        fun named(scene: GraphScene, first: List<Int>, zoom: Float = 1f, area: Rect = everything) =
            lettering.names(scene, zoom, area, 40f, first, emptyList()).map { it.node to it.side }
        val (below, above, _, left) = Name.SIDES
        // A disc under the first one's, which goes above, and one off on its own.
        val stacked = scene(listOf(Offset(0f, 0f), Offset(0f, 32f), Offset(500f, 0f)))
        assertEquals(listOf(0 to above, 1 to below, 2 to below), named(stacked, listOf(0)))
        // Two so close that only one side of the second is free.
        val beside = scene(listOf(Offset(0f, 0f), Offset(10f, 0f)))
        assertEquals(listOf(1 to below, 0 to left), named(beside, listOf(1)))
        // No room for a second name where the discs are one.
        val one = scene(listOf(Offset(0f, 0f), Offset(0f, 0f), Offset(500f, 0f)))
        assertEquals(listOf(1 to below, 2 to below), named(one, listOf(1)))
        // Discs side by side, on screen and past its edges, which one name to fifty goes over.
        val crowd = scene(List(400) { Offset(20f * (it % 20), 20f * (it / 20)) })
        assertEquals(4, named(crowd, emptyList(), area = Rect(100f, 100f, 300f, 300f)).size)
        assertEquals("discs too small to name", listOf(0 to below), named(stacked, listOf(0), zoom = 0.1f))
        assertEquals(
            "the lit ones alone, over the others", listOf(0 to below),
            lettering.names(stacked, 1f, everything, 40f, listOf(0), emptyList(), rest = false).map { it.node to it.side },
        )
        assertEquals(
            "out of sight, but not in the way", listOf(0 to above),
            named(stacked, listOf(0), area = Rect(-50f, -50f, 50f, 20f)),
        )
    }

    @Test
    fun `back goes from a file opened in the graph to the graph`() {
        val under = VaultState(doc = Open("a.md"), graph = true)
        val opened = under.opened(Open("b.md", back = Back.Graph), Arrival.Tab, null)
        assertFalse("the file covers it", opened.graph)
        assertEquals(listOf(Tab("a.md")), opened.tabs)
        val back = opened.copy(graph = true).opened(Open("a.md"), Arrival.Closing, null)
        assertTrue("what it was over comes back under it", back.graph)
        assertEquals(emptyList<Tab>(), back.tabs)
        assertFalse("a new tab is a blank page", under.blank(null).graph)
    }

    @Test
    fun `notes not written are known once a walk ran to its end`() {
        assertFalse(VaultState(indexing = true).walked(stopped = true).complete)
        val whole = VaultState(indexing = true).walked(stopped = false)
        assertTrue(whole.complete)
        assertTrue(whole.asked().walked(stopped = true).complete)
    }
}
