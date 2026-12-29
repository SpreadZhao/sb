package me.spreadzhao.sb

import android.content.Context
import android.util.LruCache
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.ratex.DisplayList
import io.ratex.RaTeXEngine
import io.ratex.RaTeXFontLoader
import io.ratex.RaTeXRenderer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.ceil

private const val FORMULA = "sb.math"

// Keep the TeX as the alternate text for selection, search and parse failures.
// A Compose placeholder must not span two paragraphs.
internal fun AnnotatedString.Builder.appendFormula(source: String) {
    if (source.isBlank()) return
    val start = length
    appendInlineContent(source, source.replace('\n', ' ').replace('\r', ' '))
    addStringAnnotation(FORMULA, source, start, length)
}

private data class LayoutKey(val source: String, val display: Boolean, val color: Int)
private class Layout(val list: DisplayList?)

// Coordinates are in em, so resizing text can reuse the layout. Bound the
// cache by drawing work, including a minimum cost for failed expressions.
private val layouts = object : LruCache<LayoutKey, Layout>(8192) {
    override fun sizeOf(key: LayoutKey, value: Layout) =
        16 + key.source.length / 8 + (value.list?.items?.size ?: 0)
}

private fun layout(context: Context, key: LayoutKey): Layout {
    layouts.get(key)?.let { return it }
    val list = try {
        RaTeXFontLoader.ensureLoaded(context)
        RaTeXEngine.parseBlocking(key.source, key.display, key.color).takeIf {
            it.items.isNotEmpty() && it.width > 0 && it.height + it.depth > 0
        }
    } catch (_: Exception) {
        null
    } catch (_: LinkageError) {
        null
    }
    return Layout(list).also { layouts.put(key, it) }
}

@Composable
private fun formula(source: String, display: Boolean, color: Color, px: Float): RaTeXRenderer? {
    val key = remember(source, display, color) { LayoutKey(source, display, color.toArgb()) }
    val context = LocalContext.current.applicationContext
    var result by remember(key) { mutableStateOf(layouts.get(key)) }
    if (result == null) {
        LaunchedEffect(key) {
            result = withContext(Dispatchers.Default) { layout(context, key) }
        }
    }
    val list = result?.list ?: return null
    return remember(list, px) {
        RaTeXRenderer(list, px, RaTeXFontLoader::getTypeface).takeIf {
            it.widthPx in 0f..32000f && it.totalHeightPx in 0f..32000f
        }
    }
}

@Composable
private fun FormulaCanvas(source: String, renderer: RaTeXRenderer) {
    val density = LocalDensity.current
    val width = with(density) { ceil(renderer.widthPx + 2f).toDp() }
    val height = with(density) { ceil(renderer.totalHeightPx).toDp() }
    Canvas(
        Modifier.horizontalScroll(rememberScrollState()).size(width, height)
            .semantics { contentDescription = source },
    ) {
        drawIntoCanvas {
            it.save()
            it.translate(1f, 0f)
            renderer.draw(it.nativeCanvas)
            it.restore()
        }
    }
}

@Composable
internal fun FormulaText(
    text: AnnotatedString,
    modifier: Modifier = Modifier,
    style: TextStyle,
    fontWeight: FontWeight? = null,
    color: Color = LocalContentColor.current,
) {
    val expressions = remember(text) {
        text.getStringAnnotations(FORMULA, 0, text.length).map { it.item }.distinct()
    }
    if (expressions.isEmpty()) {
        Text(text, modifier, color = color, style = style, fontWeight = fontWeight)
        return
    }
    BoxWithConstraints(modifier) {
        val px = with(LocalDensity.current) { style.fontSize.toPx() }
        val content = mutableMapOf<String, InlineTextContent>()
        for (tex in expressions) {
            val renderer = formula(tex, false, color, px) ?: continue
            val width = ceil(renderer.widthPx + 2f).coerceAtMost(constraints.maxWidth.toFloat())
            val height = ceil(renderer.totalHeightPx)
            val slot = Placeholder((width / px).em, (height / px).em, PlaceholderVerticalAlign.TextCenter)
            content[tex] = InlineTextContent(slot) { FormulaCanvas(tex, renderer) }
        }
        Text(text, color = color, style = style, fontWeight = fontWeight, inlineContent = content)
    }
}

@Composable
internal fun DisplayFormula(block: Block, size: Int) {
    val tex = block.text.text
    val color = MaterialTheme.colorScheme.onSurface
    val px = with(LocalDensity.current) { size.sp.toPx() }
    val renderer = formula(tex, true, color, px)
    Row(
        Modifier.fillMaxWidth().padding(start = (block.indent.coerceAtMost(4) * 14).dp, top = 12.dp, bottom = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (block.marker.isNotEmpty()) Text(block.marker, Modifier.padding(end = 10.dp), color = MaterialTheme.colorScheme.primary)
        Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
            if (renderer != null) FormulaCanvas(tex, renderer)
            else Text(block.text, Modifier.horizontalScroll(rememberScrollState()), fontFamily = FontFamily.Monospace,
                fontSize = (size - 3).sp, softWrap = false)
        }
    }
}
