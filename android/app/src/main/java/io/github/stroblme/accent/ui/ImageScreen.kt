package io.github.stroblme.accent.ui

import android.graphics.Color as AndroidColor
import android.net.Uri
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.viewinterop.AndroidView
import io.github.stroblme.accent.OpenImage
import io.github.stroblme.accent.UndrawnImage
import io.github.stroblme.accent.VaultModel
import java.io.File
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

/**
 * Show an image with the document bar, pinch zoom and one-finger zoom. [served] applies note image
 * theming; Invert overrides it for this session.
 */
@Composable
fun ImageScreen(model: VaultModel, image: OpenImage, chrome: Chrome) {
    var details by remember(image.rel) { mutableStateOf(false) }
    val context = LocalContext.current
    val colors = MaterialTheme.colorScheme
    val name = File(image.rel).name
    val dark = colors.surface.dark()
    val inverted = Inverted.files
    // Read by the loading thread, whose client is built once with the view.
    val serving by rememberUpdatedState(dark)
    val shown by rememberUpdatedState(image)
    var web by remember { mutableStateOf<WebView?>(null) }
    // At its vault path: the WebViews share one cache, and an address two files could answer to
    // would be one image shown for the other.
    val address = "accent://file/" + Uri.encode(image.rel, "/")
    // The address the page last loaded could not draw, as the script answers it: in quotes.
    var undrawn by remember { mutableStateOf<String?>(null) }
    val refused = undrawn == "\"$address\""
    DocumentFrame(
        barShown = chrome.shown,
        bar = {
            DocumentBar(name) {
                // An animation is never recoloured, so there is nothing to invert: disabled rather
                // than gone, as Contents is on a PDF with no bookmarks.
                BarToggle(
                    "Invert",
                    on = image.path in inverted,
                    onClick = { Inverted.toggle(image.path) },
                    enabled = !image.animated && !refused,
                )
                DetailsMenu { details = true }
            }
        },
    ) {
        if (refused) {
            val why = remember(address) { UndrawnImage() }
            Refused("Cannot open this image", why, Modifier.onTap(chrome))
            return@DocumentFrame
        }
        AndroidView(
            modifier = Modifier
                .fillMaxSize()
                .onTap(chrome)
                .pointerInput(Unit) {
                    // The fraction of a pixel the last step's scroll could not take.
                    var rest = Offset.Zero
                    oneFingerZoom(
                        onZoom = { anchor, step -> web?.let { rest = it.zoomAt(anchor, step, rest) } },
                        onEnd = { rest = Offset.Zero },
                    )
                },
            factory = { ctx ->
                WebView(ctx).also { web = it }.apply {
                    // The screen's size, not AndroidView's default wrap_content: a WebView whose
                    // height wraps its content lays the page out zero pixels tall, and the image,
                    // at 100 % of that, is not drawn at all.
                    layoutParams = ViewGroup.LayoutParams(MATCH_PARENT, MATCH_PARENT)
                    // For [onPageFinished]'s question alone: the page lets no script of its own run.
                    settings.javaScriptEnabled = true
                    settings.allowFileAccess = false
                    settings.allowContentAccess = false
                    // The pinch, without the on-screen buttons that come with it.
                    settings.builtInZoomControls = true
                    settings.displayZoomControls = false
                    setBackgroundColor(AndroidColor.TRANSPARENT)
                    webViewClient = object : WebViewClient() {
                        override fun shouldOverrideUrlLoading(
                            view: WebView,
                            request: WebResourceRequest,
                        ): Boolean = true

                        /**
                         * Asked once the image is in or refused, which the WebView tells nobody: it
                         * decodes kinds nothing else here reads.
                         */
                        override fun onPageFinished(view: WebView, url: String) {
                            view.evaluateJavascript(UNDRAWN) { undrawn = it }
                        }

                        /** The page asks for one thing, the image, and gets the file. */
                        override fun shouldInterceptRequest(
                            view: WebView,
                            request: WebResourceRequest,
                        ): WebResourceResponse? =
                            if (request.isForMainFrame) null else served(shown, serving)
                    }
                }
            },
            update = { web ->
                val page = imagePage(address, colors.surface)
                val load = Triple(page, dark, inverted)
                if (web.tag != load) {
                    web.tag = load
                    web.freshen(dark)
                    web.loadDataWithBaseURL("accent://file/", page, "text/html", "utf-8", null)
                }
            },
        )
    }
    if (details) DetailsSheet(onDismiss = { details = false }) {
        val file = when (image.book) {
            null -> fileDetails(model.stat(image.rel), context)
            else -> uriDetails(context, Uri.fromFile(File(image.path)))
        }
        file + withContext(Dispatchers.IO) { imageDetails(image.path) }
    }
}

/**
 * Zoom by [step] about [anchor], within the WebView's own limits. [WebView.zoomBy] zooms about the
 * view's centre, so the scroll then moves the anchor back by what the zoom moved it, plus the [rest]
 * the last step's scroll left; what is left of a whole pixel this time is returned, since a finger's
 * small steps would otherwise each lose it and the anchor drift towards the centre.
 */
@Suppress("DEPRECATION") // `scale`: the zoom just applied, synchronously, is what the scroll needs.
private fun WebView.zoomAt(anchor: Offset, step: Float, rest: Offset): Offset {
    val before = scale
    zoomBy(step)
    val moved = (anchor - Offset(width / 2f, height / 2f)) * (scale / before - 1) + rest
    val x = moved.x.roundToInt()
    val y = moved.y.roundToInt()
    scrollBy(x, y)
    return moved - Offset(x.toFloat(), y.toFloat())
}

/** The address of the page's image if it could not be drawn, else null. */
private const val UNDRAWN =
    "(i => i && !i.naturalWidth ? i.getAttribute('src') : null)(document.images[0])"

/**
 * Fit the image to the screen, enlarging small images and sizing dimensionless SVGs. No script on
 * the page runs, an SVG's neither.
 */
private fun imagePage(src: String, bg: Color): String = """
<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="script-src 'none'">
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>
  :root { color-scheme: ${if (bg.dark()) "dark" else "light"}; }
  html, body { margin: 0; height: 100%; background: ${bg.css()}; }
  img { display: block; width: 100%; height: 100%; object-fit: contain; }
</style></head><body><img src="$src"></body></html>
"""
