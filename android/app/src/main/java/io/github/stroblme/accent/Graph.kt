package io.github.stroblme.accent

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import io.github.stroblme.accent.ffi.GraphNode
import io.github.stroblme.accent.ffi.GraphSession
import io.github.stroblme.accent.ffi.Vault
import io.github.stroblme.accent.ui.title
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** A graph's files and the [links] joining them, two places in [nodes] a link. */
class GraphNodes(val nodes: List<GraphNode>, val links: IntArray) {
    private val index = nodes.withIndex().associate { (i, node) -> node.key to i }

    /** The best linked first, whose names go first. */
    val ranked: List<Int> = IntArray(nodes.size).also { n -> links.forEach { n[it]++ } }
        .let { degree -> nodes.indices.sortedByDescending { degree[it] } }

    fun indexOf(key: String?): Int? = index[key]

    /** The nodes linked with [node], either way. */
    fun near(node: Int): Set<Int> = buildSet {
        for (i in links.indices) if (links[i] == node) add(links[i xor 1])
    }
}

/**
 * A graph at one moment, x and y a node in [places]. It never changes, so what draws it off the
 * main thread and what a finger hits are the same graph.
 */
class GraphScene(val nodes: GraphNodes, val places: FloatArray) {
    fun at(node: Int) = Offset(places[2 * node], places[2 * node + 1])

    /** The links as `Canvas.drawLines` takes them, both ends of each. */
    val lines: FloatArray by lazy {
        FloatArray(2 * nodes.links.size) { places[2 * nodes.links[it / 2] + it % 2] }
    }

    /** What the nodes' middles reach over. */
    val box: Rect by lazy {
        if (places.isEmpty()) return@lazy Rect.Zero
        var box = Rect(at(0), at(0))
        for (i in nodes.nodes.indices) at(i).let {
            box = Rect(
                minOf(box.left, it.x), minOf(box.top, it.y),
                maxOf(box.right, it.x), maxOf(box.bottom, it.y),
            )
        }
        box
    }

    /** Every node on a [screen] with [margin] left at its sides, none drawn above [most]. */
    fun fit(screen: Size, margin: Offset, most: Float): Camera = Camera(
        box.center.x, box.center.y,
        minOf(
            max(screen.width - 2 * margin.x, 1f) / max(box.width, 1f),
            max(screen.height - 2 * margin.y, 1f) / max(box.height, 1f),
            most,
        ),
    )

    /** The node nearest [at], a point of the graph, of those whose disc is within [reach] of it. */
    fun hit(at: Offset, reach: Float): Int? = nodes.nodes.indices
        .map { it to (at(it) - at).getDistance() }
        .filter { (i, away) -> away <= nodes.nodes[i].radius + reach }
        .minByOrNull { it.second }?.first
}

/** Where a graph is on screen: its point in the middle, and the pixels one of its units takes. */
data class Camera(val x: Float, val y: Float, val zoom: Float) {
    fun screen(at: Offset, screen: Size) = (at - Offset(x, y)) * zoom + screen.center()

    fun world(at: Offset, screen: Size) = (at - screen.center()) / zoom + Offset(x, y)

    /** What of the graph a [screen] shows. */
    fun view(screen: Size) = Rect(world(Offset.Zero, screen), screen / zoom)

    fun panned(by: Offset) = copy(x = x - by.x / zoom, y = y - by.y / zoom)

    /** At zoom [to], what is under [at] staying there. */
    fun zoomed(to: Float, at: Offset, screen: Size): Camera {
        val held = world(at, screen)
        val moved = held - (at - screen.center()) / to
        return Camera(moved.x, moved.y, to)
    }

    private fun Size.center() = Offset(width / 2, height / 2)
}

/** A name on the graph, on one [side] of its [node]'s disc: its [text], cut to fit, and its [width]. */
class Name(val node: Int, val text: String, val width: Float, val side: Offset) {
    /** Where it goes beside a disc of [radius] at [at], [gap] away from it and [height] tall. */
    fun box(at: Offset, radius: Float, gap: Float, height: Float): Rect {
        val away = Offset(side.x * (radius + gap + width / 2), side.y * (radius + gap + height / 2))
        return Rect(at + away - Offset(width / 2, height / 2), Size(width, height))
    }

    companion object {
        val BELOW = Offset(0f, 1f)
        val SIDES = listOf(BELOW, Offset(0f, -1f), Offset(1f, 0f), Offset(-1f, 0f))
    }
}

/**
 * How names are set, in pixels: [gap] beside the disc, [height] tall, none for a disc smaller than
 * [least]. [guess] says about how wide one is, and [cut] cuts and measures it, which costs so much
 * more that only a name the guess leaves room for is asked.
 */
class Lettering(
    val gap: Float,
    val height: Float,
    private val least: Float,
    private val guess: (String) -> Float,
    private val cut: (String) -> Pair<String, Float>,
) {
    /**
     * The names [area], a part of the graph, has room for at [zoom]. Each goes on the first side of
     * its disc where it covers no other name or disc and reaches no further than [overhang] past
     * the outermost files. Those of [first] come first, in their order. With the [rest] the ones
     * shown [before] follow, so none flickers, and then the best linked files'. Without it they may
     * cover the other files' discs, which are faded. In a crowd the first few, one to fifty discs
     * and [FEW] at most, go over them all the same, to find one's way by.
     */
    fun names(
        scene: GraphScene, zoom: Float, area: Rect, overhang: Float, first: List<Int>,
        before: List<Name>, rest: Boolean = true,
    ): List<Name> {
        val nodes = scene.nodes.nodes
        fun shown(node: Int) = nodes[node].radius * zoom >= least
        fun cells(box: Rect): List<Long> {
            fun cell(v: Float) = floor(v / CELL).toLong()
            return (cell(box.top)..cell(box.bottom)).flatMap { y ->
                (cell(box.left)..cell(box.right)).map { x -> (y shl 32) + x }
            }
        }
        // What has each cell, a node's disc or a NAME. They are counted from the graph's origin, so
        // a pan finds the same names.
        val taken = HashMap<Long, Int>()
        var discs = 0
        // Past the area too, or the names at its edges would find room over the discs there.
        val around = area.inflate(area.width / 4)
        for (node in if (rest) nodes.indices else first) if (shown(node) && around.contains(scene.at(node))) {
            cells(Rect(scene.at(node) * zoom, nodes[node].radius * zoom)).forEach { taken[it] = node }
            discs++
        }
        val left = scene.box.left * zoom - overhang
        val right = scene.box.right * zoom + overhang
        fun box(name: Name) =
            name.box(scene.at(name.node) * zoom, nodes[name.node].radius * zoom, gap, height)
        fun fits(name: Name, over: Boolean): Boolean {
            val box = box(name)
            return box.left >= left && box.right <= right && cells(box).all { cell ->
                taken[cell].let { it == null || it == name.node || over && it != NAME }
            }
        }
        val sides = before.associate { it.node to it.side }
        val named = LinkedHashMap<Int, Name>()
        fun offer(node: Int, over: Boolean): Boolean {
            if (node in named || !area.contains(scene.at(node))) return false
            fun fitted(text: String, width: Float) = (listOfNotNull(sides[node]) + Name.SIDES)
                .map { Name(node, text, width, it) }.firstOrNull { fits(it, over) }
            val title = title(nodes[node].key)
            fitted(title, guess(title)) ?: return false
            val (text, width) = cut(title)
            val name = fitted(text, width) ?: return false
            cells(box(name)).forEach { taken[it] = NAME }
            named[node] = name
            return true
        }
        val kept = before.map { it.node }.filter { it < nodes.size && shown(it) }
        val order = if (rest) first + kept + scene.nodes.ranked.takeWhile(::shown) else first
        var few = min(FEW, discs / 50)
        for (node in order) if (!offer(node, over = false) && few > 0 && offer(node, over = true)) few--
        return named.values.toList()
    }

    private companion object {
        const val CELL = 16f
        const val NAME = -1
        const val FEW = 16
    }
}

/**
 * One graph the reader looks at, of the files linked with [roots] or of the whole vault without
 * any. It is kept while the app runs, so its nodes settle once and it is found as it was left.
 */
class GraphView(roots: List<String> = emptyList()) {
    private val session = GraphSession()
    private val settling = Mutex()

    var roots by mutableStateOf(roots)

    /** What there is to draw, null until the vault has answered. */
    var scene by mutableStateOf<GraphScene?>(null)
        private set

    /** Where the reader moved it, null for all of it fitted on screen. */
    var camera by mutableStateOf<Camera?>(null)

    /** The file tapped last, lit with its links. */
    var tapped by mutableStateOf<String?>(null)

    /** The graph as the core has it, which [scene] follows a frame at a time. */
    private var latest = GraphScene(GraphNodes(emptyList(), IntArray(0)), FloatArray(0))

    /**
     * Ask [vault] what the graph shows now and move the nodes until they rest, a step a frame and
     * off the main thread, or only show them where they come to rest unless [animated]. Cancelled,
     * it goes on from there the next time.
     */
    suspend fun settle(vault: Vault, unwritten: Boolean, animated: Boolean) =
        withContext(Dispatchers.Default) {
            settling.withLock {
                session.show(vault, roots, unwritten)?.let {
                    latest = GraphScene(GraphNodes(it.nodes, it.links.ints()), it.places.floats())
                    // A file gone from the graph is let go, as the strip that named it is.
                    if (latest.nodes.indexOf(tapped) == null) tapped = null
                }
                // A few files have settled before the first frame, so they open where they rest.
                val still = System.nanoTime() + HEAD_START_NS
                while (true) {
                    val began = System.nanoTime()
                    val places = session.step() ?: break
                    latest = GraphScene(latest.nodes, places.floats())
                    ensureActive()
                    if (!animated || began < still) continue
                    scene = latest
                    delay((FRAME_NS - (System.nanoTime() - began)) / 1_000_000)
                }
                scene = latest
            }
        }

    private companion object {
        const val FRAME_NS = 16_600_000L
        const val HEAD_START_NS = 100_000_000L
    }
}

/** A vault's graphs: the [whole] vault, and over it the links [around] one file, once asked for. */
class Graphs {
    val whole = GraphView()

    var around by mutableStateOf<GraphView?>(null)

    /** The one on screen. */
    val view: GraphView get() = around ?: whole

    /** The links of the file at [rel], beside those already [around] a file. */
    fun show(rel: String) {
        val now = around ?: return run { around = GraphView(listOf(rel)) }
        now.roots += rel
        now.camera = null
    }
}

private fun ByteArray.little() = ByteBuffer.wrap(this).order(ByteOrder.LITTLE_ENDIAN)

private fun ByteArray.ints() = IntArray(size / 4).also { little().asIntBuffer().get(it) }

private fun ByteArray.floats() = FloatArray(size / 4).also { little().asFloatBuffer().get(it) }
