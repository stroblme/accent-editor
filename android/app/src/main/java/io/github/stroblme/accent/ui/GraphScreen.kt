package io.github.stroblme.accent.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color as AndroidColor
import android.graphics.Paint
import android.graphics.RectF
import android.text.TextPaint
import android.text.TextUtils
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateDecay
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.exponentialDecay
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.toRect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.toSize
import androidx.core.graphics.withSave
import io.github.stroblme.accent.Camera
import io.github.stroblme.accent.GraphScene
import io.github.stroblme.accent.GraphView
import io.github.stroblme.accent.Lettering
import io.github.stroblme.accent.Name
import io.github.stroblme.accent.VaultModel
import io.github.stroblme.accent.VaultState
import io.github.stroblme.accent.ffi.GraphNode
import io.github.stroblme.accent.ffi.GraphPaint
import java.io.File
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The vault's graph over the document in front, or the links of the files asked for in it. */
@Composable
fun GraphScreen(model: VaultModel, state: VaultState, chrome: Chrome) {
    val graphs = model.graphs()
    val view = graphs.view
    val vault = File(state.root.orEmpty()).name
    DocumentFrame(
        barShown = chrome.shown,
        bar = {
            val from = view.roots.lastOrNull()
            DocumentBar(from?.let { "Links of ${title(it)}" } ?: vault) {}
        },
        modifier = Modifier.background(MaterialTheme.colorScheme.surface),
    ) {
        Crossfade(view, animationSpec = stepping(), label = "graph") { shown ->
            LaunchedEffect(shown, shown.roots, state.revision, state.complete) {
                // The scale the system runs every animation at, 0 with animations off.
                val scale = currentCoroutineContext()[MotionDurationScale]?.scaleFactor
                model.settle(shown, animated = scale != 0f)
            }
            GraphCanvas(shown, state.front, chrome)
        }
        // Said only of an answer that takes its time, so a small vault's graph opens without it.
        val slow by produceState(false, view) {
            value = false
            delay(SLOW_MS)
            value = true
        }
        val none = view.scene?.nodes?.nodes?.isEmpty()
        if (none ?: slow) {
            Text(
                if (none == null || state.indexing) "Looking for links…" else "No file links to another yet.",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.align(Alignment.Center).padding(Gutter),
            )
        }
        val node = view.scene?.nodes?.run { indexOf(view.tapped)?.let(nodes::get) }
        AnimatedVisibility(
            visible = node != null,
            enter = slideInVertically(arriving()) { it } + fadeIn(arriving()),
            exit = slideOutVertically(leaving()) { it } + fadeOut(leaving()),
            modifier = Modifier.align(Alignment.BottomCenter),
        ) {
            // The file it named stays on it while it leaves.
            var last by remember { mutableStateOf(node) }
            if (node != null) last = node
            last?.let { file ->
                Strip(
                    file,
                    folder = VaultModel.parentOf(file.key).ifEmpty { vault },
                    onOpen = { model.openFromGraph(file.key, file.unwritten) },
                    onLinks = if (file.key in view.roots) null else ({ graphs.show(file.key) }),
                )
            }
        }
    }
}

private val GraphNode.unwritten: Boolean get() = paint == GraphPaint.Ghost

/** Whether it is too large to draw every frame. */
private val GraphScene.large: Boolean get() = nodes.nodes.size + nodes.links.size / 2 > LIVE

/** The file tapped in the graph, and what can be done with it. */
@Composable
private fun Strip(file: GraphNode, folder: String, onOpen: () -> Unit, onLinks: (() -> Unit)?) {
    Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surface).stopsHere()) {
        HorizontalDivider()
        Column(Modifier.padding(start = Gutter, end = Gutter, top = 12.dp)) {
            Text(
                title(file.key),
                style = MaterialTheme.typography.titleMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                if (file.unwritten) "Not written yet" else folder,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis,
            )
        }
        Row(Modifier.padding(horizontal = 4.dp, vertical = 4.dp)) {
            TextButton(onClick = onOpen) { Text(if (file.unwritten) "Create" else "Open") }
            if (onLinks != null) TextButton(onClick = onLinks) { Text("Show Its Links") }
        }
    }
}

/** [view] drawn and moved by the fingers, the file at [front] marked. */
@Composable
private fun GraphCanvas(view: GraphView, front: String?, chrome: Chrome) {
    val density = LocalDensity.current
    val colors = MaterialTheme.colorScheme
    val look = remember(colors.onSurface, colors.primary, colors.surface, density) {
        Look(colors.onSurface, colors.primary, colors.surface, density.density, with(density) { 12.sp.toPx() })
    }
    val dp = look.dp
    var screen by remember { mutableStateOf(Size.Zero) }
    var picture by remember { mutableStateOf<Picture?>(null) }
    val scope = rememberCoroutineScope()
    val read by rememberUpdatedState(front)

    fun fit(scene: GraphScene) = scene.fit(screen, Offset(look.side(scene), 88 * dp), most = MOST_FIT * dp)

    LaunchedEffect(view, look, screen) {
        if (screen.isEmpty()) return@LaunchedEffect
        val lettering = look.lettering()
        // The picture shown before this one, drawn over once no frame holds it any more.
        var spare: Bitmap? = null
        snapshotFlow {
            view.scene?.let {
                Ask(it, view.camera ?: fit(it), screen, look, view.tapped, read, view.roots.isEmpty())
            }
        }.collect { ask ->
            val was = picture
            if (ask == null || ask.answeredBy(was)) return@collect
            val next = withContext(Dispatchers.Default) { ask.paint(was, lettering, spare) }
            picture = next
            if (next.still !== was?.still) {
                spare = was?.still
                repeat(2) { withFrameNanos {} }
            }
        }
    }

    /** Moved by [pan] and zoomed by [step] about [centroid], no further out than a fit. */
    fun move(centroid: Offset, pan: Offset, step: Float) {
        val scene = view.scene ?: return
        val fit = fit(scene)
        val now = view.camera ?: fit
        val zoom = (now.zoom * step).coerceIn(min(fit.zoom, now.zoom), max(MOST * dp, now.zoom))
        val to = now.panned(pan).zoomed(zoom, centroid, screen)
        view.camera = to.copy(
            x = to.x.coerceIn(scene.box.left, scene.box.right),
            y = to.y.coerceIn(scene.box.top, scene.box.bottom),
        )
    }

    /** Light the file at [at], or let the one lit go; the tap is the chrome's where neither is. */
    fun tap(at: Offset): Boolean {
        val scene = view.scene ?: return false
        val camera = view.camera ?: fit(scene)
        val point = camera.world(at, screen)
        val marked = scene.nodes.indexOf(front)
            ?.takeIf { (scene.at(it) - point).getDistance() * camera.zoom <= look.ring(scene, it, camera.zoom) }
        val hit = marked ?: scene.hit(point, FINGER * dp / camera.zoom)
        val was = view.tapped
        view.tapped = hit?.let { scene.nodes.nodes[it].key }
        // Out from under the strip that names it.
        val under = hit?.let { camera.screen(scene.at(it), screen).y - (screen.height - STRIP * dp) } ?: 0f
        if (under > 0) scope.launch {
            var last = 0f
            animate(0f, under, animationSpec = arriving()) { y, _ ->
                move(Offset.Zero, Offset(0f, last - y), 1f)
                last = y
            }
        }
        return hit != null || was != null
    }

    val lit = picture?.lit
    val dim by animateFloatAsState(
        when {
            lit == null -> 1f
            lit.tapped -> TAPPED_DIM
            else -> FRONT_DIM
        },
        animationSpec = stepping(),
        label = "dim",
    )
    Canvas(
        Modifier
            .fillMaxSize()
            .clipToBounds()
            .onSizeChanged { screen = it.toSize() }
            .semantics { contentDescription = "Graph" }
            .onTap(chrome, claimed = ::tap)
            .pointerInput(view, look) {
                oneFingerZoom(onZoom = { anchor, step -> move(anchor, Offset.Zero, step) })
            }
            .pointerInput(view, look) {
                var pinched = false
                var thrown: Job? = null
                panZoom(
                    onDown = {
                        thrown?.cancel()
                        pinched = false
                    },
                    onGesture = { centroid, pan, step ->
                        if (step != 1f) pinched = true
                        move(centroid, pan, step)
                    },
                    onEnd = { velocity ->
                        if (!pinched) thrown = scope.launch {
                            var last = Offset.Zero
                            AnimationState(
                                Offset.VectorConverter, Offset.Zero, Offset(velocity.x, velocity.y),
                            ).animateDecay(exponentialDecay()) {
                                move(Offset.Zero, value - last, 1f)
                                last = value
                            }
                        }
                    },
                )
            },
    ) {
        val now = picture ?: return@Canvas
        val camera = view.camera ?: fit(now.scene)
        drawIntoCanvas { now.draw(it.nativeCanvas, camera, size, dim) }
    }
}

/** What the graph is drawn in: the page's colours, [dp] pixels to one of its own. */
private data class Look(val ink: Color, val accent: Color, val page: Color, val dp: Float, val text: Float) {
    /** The five hues after the accent, a sixth of the wheel apart as the desktop's are. */
    private val lanes = FloatArray(3).let { hsv ->
        AndroidColor.colorToHSV(accent.toArgb(), hsv)
        (1..5).map { Color.hsv((hsv[0] + 60 * it) % 360, hsv[1], hsv[2]) }
    }

    /** What a file is painted in, faded to [dim]. */
    fun colour(paint: GraphPaint, dim: Float): Int = when (paint) {
        GraphPaint.Ink -> faded(dim)
        is GraphPaint.Lane -> faded(dim, lanes[paint.hue.toInt() - 1])
        GraphPaint.Faint -> faded(FAINT * dim)
        GraphPaint.Ghost -> faded(RING * dim)
    }

    /**
     * [colour] at [alpha] over the page, itself opaque: links crossing by the thousand cover the
     * files no more than a single one does, and none shows through a file.
     */
    fun faded(alpha: Float, colour: Color = ink): Int = colour.copy(alpha = alpha).compositeOver(page).toArgb()

    /** The ring round a marked file, which stays wide enough to see however far out the graph is. */
    fun ring(scene: GraphScene, node: Int, zoom: Float) =
        max(scene.nodes.nodes[node].radius * zoom, 3 * dp) + 4 * dp

    /** What a fit leaves at the sides, half a name where the graph is small enough to name them all. */
    fun side(scene: GraphScene) = (if (scene.large) 32f else NAME_WIDTH / 2 + 4) * dp

    fun textPaint() = TextPaint(Paint.ANTI_ALIAS_FLAG).also {
        it.textSize = text
        it.textAlign = Paint.Align.CENTER
    }

    fun lettering(): Lettering {
        val paint = textPaint()
        val cut = HashMap<String, Pair<String, Float>>()
        return Lettering(
            gap = NAME_GAP * dp,
            height = paint.fontSpacing,
            least = NAMED * dp,
            guess = { min(it.length * text / 2, NAME_WIDTH * dp) },
            cut = { name ->
                cut.getOrPut(name) {
                    val short = TextUtils.ellipsize(name, paint, NAME_WIDTH * dp, TextUtils.TruncateAt.END)
                    short.toString() to paint.measureText(short, 0, short.length)
                }
            },
        )
    }
}

/**
 * What the canvas shows next: [scene] at [camera], the file being [read] marked and the one
 * [tapped] lit, or in the [whole] vault the one read while none is.
 */
private data class Ask(
    val scene: GraphScene, val camera: Camera, val screen: Size, val look: Look,
    val tapped: String?, val read: String?, val whole: Boolean,
) {
    private val marked = scene.nodes.indexOf(read)
    private val hit = scene.nodes.indexOf(tapped)
    private val light = hit ?: marked.takeIf { whole }
    private val view = camera.view(screen)

    /** Whether [old] is drawn at these places and this zoom, and reaches past the screen's edges. */
    private fun drawnBy(old: Picture?): Boolean {
        if (old == null || old.scene !== scene || old.look != look || old.zoom != camera.zoom) return false
        val seen = view.intersect(scene.box.inflate(MOST_RADIUS))
        return seen.isEmpty || old.area.contains(seen.topLeft) && old.area.contains(seen.bottomRight)
    }

    fun answeredBy(old: Picture?) = drawnBy(old) && old?.marked == marked &&
        old?.lit?.node == light && old?.lit?.tapped != (hit == null)

    /** The names, and for a large graph the [Picture.still], on [spare] if it is the size. */
    suspend fun paint(was: Picture?, lettering: Lettering, spare: Bitmap?): Picture {
        val old = was.takeIf(::drawnBy)
        val area = old?.area ?: view.run {
            Rect(left - width / 8, top - height / 8, right + width / 8, bottom + height / 8)
        }
        val lit = light?.let { Lit(scene, it, tapped = hit != null) }
        return Picture(
            scene, look, camera.zoom, area, marked, lit,
            names = lettering.names(
                scene, camera.zoom, area,
                overhang = look.side(scene) - 4 * look.dp,
                first = listOfNotNull(hit, marked) + lit?.near.orEmpty(),
                before = was?.takeIf { it.scene.nodes === scene.nodes }?.names.orEmpty(),
                // Faded as far as a tap fades them, the other names could not be read.
                rest = hit == null,
            ),
            still = if (scene.large) old?.still ?: still(area, spare) else null,
        )
    }

    /** Every link and disc in [area], a band of it at a time on as many cores as there are. */
    private suspend fun still(area: Rect, spare: Bitmap?): Bitmap {
        val width = (area.width * camera.zoom).roundToInt()
        val height = (area.height * camera.zoom).roundToInt()
        val bitmap = spare?.takeIf { it.width == width && it.height == height }
            ?.also { it.eraseColor(AndroidColor.TRANSPARENT) }
            ?: Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        coroutineScope {
            for (band in 0 until BANDS) launch {
                val (top, bottom) = height * band / BANDS to height * (band + 1) / BANDS
                Canvas(bitmap).run {
                    clipRect(0, top, width, bottom)
                    scale(camera.zoom, camera.zoom)
                    translate(-area.left, -area.top)
                    val drawn = Rect(area.left, area.top + top / camera.zoom, area.right, area.top + bottom / camera.zoom)
                    drawAll(scene, drawn.inflate(MOST_RADIUS), camera.zoom, look, dim = 1f, line = 0f)
                }
            }
        }
        bitmap.prepareToDraw()
        return bitmap
    }
}

/** A [node] lit, [tapped] or the file being read, with the files [near] it and the [lines] there. */
private class Lit(scene: GraphScene, val node: Int, val tapped: Boolean) {
    private val joined = scene.nodes.near(node)
    val near = scene.nodes.ranked.filter { it in joined }
    val lines = near.flatMap { listOf(scene.at(node), scene.at(it)) }
        .flatMap { listOf(it.x, it.y) }.toFloatArray()

    operator fun contains(other: Int) = other == node || other in joined
}

/**
 * The graph as far as it is drawn ahead of a frame, off the main thread: the [names] there is room
 * for in [area], what is [lit], and for a graph too large to draw every frame everything but those
 * as a [still] picture of [area], which a pan or a pinch moves until the next one is there.
 */
private class Picture(
    val scene: GraphScene, val look: Look, val zoom: Float, val area: Rect, val marked: Int?,
    val lit: Lit?, val names: List<Name>, val still: Bitmap?,
) {
    /** Draw it on a [screen] at [camera], what is not lit faded to [dim]. */
    fun draw(canvas: Canvas, camera: Camera, screen: Size, dim: Float) {
        val nodes = scene.nodes.nodes
        val dp = look.dp
        val view = camera.view(screen).inflate(MOST_RADIUS)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        canvas.withSave {
            translate(screen.width / 2, screen.height / 2)
            scale(camera.zoom, camera.zoom)
            translate(-camera.x, -camera.y)
            if (still == null) {
                drawAll(scene, view, camera.zoom, look, dim, dp / camera.zoom)
            } else {
                paint.alpha = (255 * dim).roundToInt()
                drawBitmap(still, null, RectF(area.left, area.top, area.right, area.bottom), paint)
            }
            if (lit != null) {
                paint.color = look.faded(FAINT)
                paint.strokeWidth = dp / camera.zoom
                drawLines(lit.lines, paint)
                for (node in lit.near) {
                    if (view.contains(scene.at(node))) drawDisc(scene, node, camera.zoom, look, paint)
                }
                drawDisc(scene, lit.node, camera.zoom, look, paint, least = 3f)
            }
            if (marked != null) {
                paint.color = look.accent.toArgb()
                paint.style = Paint.Style.FILL
                val at = scene.at(marked)
                drawCircle(at.x, at.y, max(nodes[marked].radius, 3 * dp / camera.zoom), paint)
            }
            for ((node, colour) in listOf(marked to look.accent, lit?.node to look.ink)) {
                if (node == null || colour == look.ink && node == marked) continue
                paint.color = colour.toArgb()
                paint.style = Paint.Style.STROKE
                paint.strokeWidth = 2 * dp / camera.zoom
                val at = scene.at(node)
                drawCircle(at.x, at.y, look.ring(scene, node, camera.zoom) / camera.zoom - paint.strokeWidth / 2, paint)
            }
        }
        val text = look.textPaint()
        val backdrop = Paint(Paint.ANTI_ALIAS_FLAG).also { it.color = look.page.copy(alpha = BACKDROP).toArgb() }
        for (name in names) {
            val at = camera.screen(scene.at(name.node), screen)
            val box = name.box(at, nodes[name.node].radius * camera.zoom, NAME_GAP * dp, text.fontSpacing)
            if (!box.overlaps(screen.toRect())) continue
            canvas.drawRoundRect(
                box.left - 2 * dp, box.top, box.right + 2 * dp, box.bottom, 4 * dp, 4 * dp, backdrop,
            )
            val faint = if (nodes[name.node].unwritten) FAINT else 1f
            text.color = look.ink.copy(alpha = if (lit == null || name.node in lit) faint else faint * dim).toArgb()
            canvas.drawText(name.text, box.center.x, box.top - text.ascent(), text)
        }
    }
}

/**
 * Every link of [scene] and the discs in [view], faded to [dim]. A [line] of no width is a pixel
 * wide and not smoothed, a third of the cost where links cross by the ten thousand.
 */
private fun Canvas.drawAll(
    scene: GraphScene, view: Rect, zoom: Float, look: Look, dim: Float, line: Float,
) {
    val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    paint.color = look.faded(EDGE * dim)
    paint.strokeWidth = line
    paint.isAntiAlias = line > 0
    drawLines(scene.lines, paint)
    paint.isAntiAlias = true
    for (node in scene.nodes.nodes.indices) {
        if (view.contains(scene.at(node))) drawDisc(scene, node, zoom, look, paint, dim)
    }
}

/** The disc of [node], or the ring of a note not written yet, at least [least] dp wide. */
private fun Canvas.drawDisc(
    scene: GraphScene, node: Int, zoom: Float, look: Look, paint: Paint, dim: Float = 1f, least: Float = LEAST,
) {
    val file = scene.nodes.nodes[node]
    val at = scene.at(node)
    val radius = max(file.radius, least * look.dp / zoom)
    paint.color = look.colour(file.paint, dim)
    paint.style = if (file.unwritten) Paint.Style.STROKE else Paint.Style.FILL
    paint.strokeWidth = min(1.5f * look.dp / zoom, radius / 2)
    drawCircle(at.x, at.y, if (file.unwritten) radius - paint.strokeWidth / 2 else radius, paint)
}

/** The desktop's alphas (`theme.rs`): links, what is not lit, faint files, rings and backdrops. */
private const val EDGE = 0.2f
private const val TAPPED_DIM = 0.35f
private const val FRONT_DIM = 0.6f
private const val FAINT = 0.6f
private const val RING = 0.4f
private const val BACKDROP = 0.7f

/** The most a graph is enlarged, one of its units being a dp at 1. */
private const val MOST = 4f

/** The most a graph is enlarged to fill the screen, which leaves a few files the size they are. */
private const val MOST_FIT = 1.5f

/** The largest radius the core gives a node, in the graph's units. */
private const val MOST_RADIUS = 12f

/** The bands a still picture is drawn in, more than the cores as the middle ones take longest. */
private const val BANDS = 12

/** How many files and links are drawn afresh every frame, which past it move as a picture. */
private const val LIVE = 3000

/** In dp: the least radius a disc is drawn at and one is named at, and how names are set. */
private const val LEAST = 0.75f
private const val NAMED = 3f
private const val NAME_GAP = 3f
private const val NAME_WIDTH = 140f

/** In dp: how near a node a finger finds it, and the foot of the screen the strip covers. */
private const val FINGER = 24f
private const val STRIP = 160f
