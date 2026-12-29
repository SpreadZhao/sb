package me.spreadzhao.sb

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Color as AndroidColor
import android.webkit.*
import android.widget.FrameLayout
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.net.toUri
import java.io.ByteArrayInputStream

private const val ORIGIN = "https://sb.invalid"
private fun Color.css() = "#%06x".format(toArgb() and 0xffffff)

// At viewport scale 1, a CSS pixel is a dp. Use the same SP conversion as
// Compose text, including Android's nonlinear accessibility font scaling.
internal fun Density.queryFontSize(size: Int): Float = size.sp.toDp().value

/** The port has just one message type, the layout height in CSS pixels. */
private fun document(html: String, colors: ColorScheme, size: Float) = with(colors) {
    """
    <!doctype html><html><head>
    <meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:">
    <meta name="viewport" content="width=device-width,initial-scale=1">
    <style>
    :root{color-scheme:${if (surface.luminance() < .5f) "dark" else "light"};color:${onSurface.css()};font:${size}px/1.45 system-ui,sans-serif}
    body{display:flow-root;margin:0;padding:2px 0;overflow-wrap:anywhere}
    *{box-sizing:border-box;max-width:100%}
    a{color:${primary.css()};text-underline-offset:.18em}
    input,select,textarea,button{accent-color:${primary.css()};font:inherit;color:inherit;min-height:42px;
        background:${surfaceContainerHigh.css()};border:1px solid ${outlineVariant.css()};border-radius:14px;padding:.45em .75em}
    input:is([type=checkbox],[type=radio]){min-height:auto;width:1.15em;height:1.15em}
    button{background:${secondaryContainer.css()};color:${onSecondaryContainer.css()};border:0;border-radius:24px}
    button:disabled{opacity:.48}
    :focus-visible{outline:2px solid ${primary.css()};outline-offset:-2px}
    nav{flex-wrap:wrap;font-size:.9em}
    table{width:100%;border-collapse:collapse;text-align:left;font-size:.94em}
    th,td{padding:.65em .3em;border-bottom:1px solid ${outlineVariant.css()};vertical-align:top}
    th{color:${onSurfaceVariant.css()};font-weight:500}
    @media(max-width:520px){
      table:has(thead) thead{display:none}
      table:has(thead) tbody>tr:not([hidden]){display:block;padding:.65em 0;border-bottom:1px solid ${outlineVariant.css()}}
      table:has(thead) tbody>tr>td{display:block;padding:.15em 0;border:none}
      table:has(thead) td::before{content:attr(data-sb-label);color:${onSurfaceVariant.css()};font-size:.8em}
    }
    [hidden]{display:none!important}
    </style>
    <script>
    window.addEventListener('message', function receiveLayoutPort(e) {
      if (e.data !== 'layout' || !e.ports.length) return;
      window.removeEventListener('message', receiveLayoutPort);
      const port = e.ports[0];
      for (const table of document.querySelectorAll('table')) {
        const headers = table.tHead?.rows[0]?.cells;
        if (!headers) continue;
        for (const body of table.tBodies) for (const row of body.rows) {
          for (const cell of row.cells) {
            const label = headers[cell.cellIndex]?.textContent.trim();
            if (label) cell.dataset.sbLabel = label + '  ';
          }
        }
      }
      const resize = new ResizeObserver(() =>
        port.postMessage(String(Math.ceil(document.body.getBoundingClientRect().height))));
      resize.observe(document.body);
    });
    </script>
    </head><body>$html</body></html>
    """.trimIndent()
}

/** Hold at most one paused document so Back retains the repository's own JS state. */
internal class QueryWidgets {
    private var cached: QueryView? = null
    private var closed = false

    fun take(context: Context, page: Page, index: Int, html: String, size: Float, colors: ColorScheme): QueryView {
        val view = cached
        cached = null
        if (view != null) {
            if (view.page === page && view.index == index && view.html == html && view.size == size) {
                view.onResume()
                return view
            }
            view.dispose()
        }
        return QueryView(context, page, index, html, size, colors)
    }

    fun release(view: QueryView) {
        view.resize = null
        view.follow = null
        view.onPause()
        cached?.dispose()
        if (closed) view.dispose() else cached = view
    }

    fun clear() {
        cached?.dispose()
        cached = null
    }

    fun close() {
        closed = true
        clear()
    }
}

// Constructed only from Compose. This view is never inflated from XML.
@SuppressLint("SetJavaScriptEnabled", "ViewConstructor")
internal class QueryView(
    context: Context, val page: Page, val index: Int, val html: String, val size: Float, colors: ColorScheme,
) : WebView(context) {
    var resize: ((Int) -> Unit)? = null
    var follow: ((String) -> Unit)? = null
    var measured = 96
        private set
    private var port: WebMessagePort? = null
    private val base = ORIGIN.toUri().buildUpon().path("/${page.path}").build()

    init {
        setBackgroundColor(AndroidColor.TRANSPARENT)
        isVerticalScrollBarEnabled = false
        settings.apply {
            // The CSS font size already includes the user's system font scale.
            textZoom = 100
            allowFileAccess = false
            allowContentAccess = false
            blockNetworkLoads = true
            javaScriptCanOpenWindowsAutomatically = false
            setSupportMultipleWindows(false)
            setSupportZoom(false)
            javaScriptEnabled = true
        }
        webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) =
                WebResourceResponse("text/plain", "utf-8", ByteArrayInputStream(byteArrayOf()))

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (request.isForMainFrame && request.hasGesture() && request.method == "GET") {
                    val uri = request.url
                    val link = when {
                        uri.scheme == base.scheme && uri.encodedAuthority == base.encodedAuthority ->
                            uri.toString().removePrefix(ORIGIN)
                        uri.scheme in listOf("https", "http", "mailto") -> uri.toString()
                        else -> null
                    }
                    if (link != null) post { follow?.invoke(link) }
                }
                return true
            }

            override fun onPageFinished(view: WebView, url: String) {
                if (port != null || url.toUri().host != base.host) return
                val channel = createWebMessageChannel()
                port = channel[0]
                channel[0].setWebMessageCallback(object : WebMessagePort.WebMessageCallback() {
                    override fun onMessage(port: WebMessagePort, message: WebMessage) {
                        val height = message.data?.toIntOrNull()?.coerceIn(4, 12000) ?: return
                        measured = height
                        resize?.invoke(height)
                    }
                })
                postWebMessage(WebMessage("layout", arrayOf(channel[1])), ORIGIN.toUri())
            }
        }
        loadDataWithBaseURL(base.toString(), document(html, colors, size), "text/html", "utf-8", null)
    }

    fun dispose() {
        port?.close()
        webViewClient = WebViewClient()
        destroy()
    }
}

@Composable
internal fun InteractiveQuery(
    widgets: QueryWidgets, page: Page, index: Int, html: String, size: Int, follow: (String) -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val scaled = LocalDensity.current.queryFontSize(size)
    if (!remember { WebView.getCurrentWebViewPackage() != null }) {
        Text("Enable Android System WebView to display this interactive result.")
        return
    }
    key(widgets, page, index, html, scaled) {
        var height by remember { mutableIntStateOf(96) }
        AndroidView(
            factory = { context ->
                val view = widgets.take(context, page, index, html, scaled, colors)
                view.resize = { height = it }
                view.follow = follow
                height = view.measured
                FrameLayout(context).apply { addView(view) }
            },
            modifier = Modifier.fillMaxWidth().height(height.dp),
            onRelease = { holder ->
                val view = holder.getChildAt(0) as QueryView
                holder.removeAllViews()
                widgets.release(view)
            },
        )
    }
}
