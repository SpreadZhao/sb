package me.spreadzhao.sb

import android.util.JsonReader
import androidx.compose.material3.ColorScheme
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.BaselineShift
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.em
import org.json.JSONObject
import org.json.JSONTokener

internal enum class Kind { Text, Math, Code, Query, Image, Rule, Header, Row, Web, Property }

internal data class Block(
    val kind: Kind,
    val text: AnnotatedString,
    val heading: Int = 0,
    val marker: String = "",
    val indent: Int = 0,
    val quote: Boolean = false,
    val arg: String = "",
    val cells: List<AnnotatedString> = emptyList(),
    val table: Int = 0,
    val property: Property? = null,
) {
    val searchable get() = if (cells.isEmpty()) text.text else cells.joinToString("  ") { it.text }
}

internal data class Property(val name: String?, val value: Any)

internal data class Note(
    val title: String,
    val target: Int?,
    val blocks: List<Block>,
    val outline: List<Int>,
    val anchors: Map<String, Int>,
)

/** Fold the flat JNI stream once, off the UI thread. Compose lays out only visible blocks. */
internal class NoteBuilder(private val colors: ColorScheme, private val follow: (String) -> Unit, private val expanded: Boolean) {
    private val blocks = mutableListOf<Block>()
    private val outline = mutableListOf<Int>()
    private val anchors = mutableMapOf<String, Int>()
    private val lists = ArrayDeque<Long>()
    private val starts = mutableMapOf<String, ArrayDeque<Int>>()
    private val links = ArrayDeque<String>()
    private val spans = ArrayDeque<String>()
    private var target: Int? = null
    private var title = ""
    private var text = AnnotatedString.Builder()
    private var heading = 0
    private var quote = 0
    private var marker = ""
    private var image: Pair<Int, String>? = null
    private var language = ""
    private var table = 0
    private var row: MutableList<AnnotatedString>? = null
    private var header = false

    private val bold = SpanStyle(fontWeight = FontWeight.Bold)
    private val emphasis = SpanStyle(fontStyle = FontStyle.Italic)
    private val code = SpanStyle(
        fontFamily = FontFamily.Monospace, fontSize = 0.9.em,
        background = colors.surfaceContainerHighest, color = colors.onSurface,
    )
    private val linkStyle = TextLinkStyles(
        style = SpanStyle(color = colors.primary, textDecoration = TextDecoration.Underline),
        pressedStyle = SpanStyle(background = colors.primaryContainer),
    )
    private val superscript = SpanStyle(baselineShift = BaselineShift.Superscript, fontSize = 0.75.em)

    fun build(data: ByteArray, markdown: Boolean, hit: SearchHit? = null, introOnly: Boolean = false): Note {
        if (markdown) {
            val events = if (expanded) data else Native.parse(data, hit?.line ?: 0)
            JsonReader(events.inputStream().reader(Charsets.UTF_8)).use {
                it.beginArray()
                while (it.hasNext()) {
                    val key = it.nextString()
                    val value = it.nextString()
                    if (introOnly && key == "fence" && value == "sb-query") break
                    event(key, value)
                }
                if (!introOnly) it.endArray()
            }
            finish()
        } else {
            data.decodeToString().lineSequence().forEach {
                blocks.add(Block(Kind.Text, AnnotatedString(it.ifEmpty { " " })))
            }
        }
        var next = 1
        for (index in outline) {
            while ("sb-heading-$next" in anchors) next++
            anchors["sb-heading-${next++}"] = index
        }
        val position = if (hit?.field != null) {
            blocks.indexOfFirst { block ->
                block.property?.let { it.name == null || it.name == hit.field.firstOrNull() } == true
            }.takeIf { it >= 0 }
        } else target?.takeIf { it in blocks.indices }
        if (position != null && hit?.kind == "body" && hit.matched.isNotEmpty()) {
            val block = blocks[position]
            fun mark(value: AnnotatedString): AnnotatedString {
                val start = value.text.indexOf(hit.matched, ignoreCase = true)
                if (start < 0) return value
                return AnnotatedString.Builder(value).apply {
                    addStyle(SpanStyle(background = colors.tertiaryContainer, color = colors.onTertiaryContainer),
                        start, start + hit.matched.length)
                }.toAnnotatedString()
            }
            blocks[position] = block.copy(text = mark(block.text), cells = block.cells.map(::mark))
        }
        return Note(title, position, blocks, outline, anchors)
    }

    private fun finish(kind: Kind = Kind.Text, arg: String = "") {
        if (text.length == 0 && kind == Kind.Text) return
        if (heading > 0) outline.add(blocks.size)
        blocks.add(
            Block(kind, text.toAnnotatedString(), heading, marker, (lists.size - 1).coerceAtLeast(0),
                quote > 0, arg, row.orEmpty(), table)
        )
        text = AnnotatedString.Builder()
        marker = ""
        heading = 0
        row = null
        starts.clear()
        links.clear()
        spans.clear()
    }

    private fun begin(name: String) {
        starts.getOrPut(name) { ArrayDeque() }.addLast(text.length)
    }

    private fun end(name: String) = starts[name]?.removeLastOrNull() ?: -1

    private fun style(start: Int, style: SpanStyle) {
        if (start in 0 until text.length) text.addStyle(style, start, text.length)
    }

    private fun link(start: Int, target: String) {
        if (start !in 0 until text.length || target.isEmpty()) return
        text.addLink(LinkAnnotation.Clickable(target, linkStyle) { follow(target) }, start, text.length)
    }

    private fun property(name: String?, value: Any) {
        val label = if (name == null) value.toString() else "$name  $value"
        blocks.add(Block(Kind.Property, AnnotatedString(label), property = Property(name, value)))
    }

    private fun event(key: String, value: String) {
        when (key) {
            "meta" -> {
                val fields = JSONTokener(value).nextValue()
                if (fields is JSONObject) {
                    title = fields.optString("title")
                    fields.keys().forEach { property(it, fields.get(it)) }
                } else property(null, fields)
            }
            "yaml" -> if (value.isNotBlank()) property(null, value)
            "target" -> target = blocks.size
            "text" -> text.append(value)
            "break" -> finish()
            "heading" -> { finish(); heading = value.toInt() }
            "quote" -> {
                finish()
                quote++
                if (value.isNotEmpty()) {
                    text.append(value)
                    style(0, bold.copy(color = colors.primary))
                    text.append("\n")
                }
            }
            "/quote" -> { finish(); quote-- }
            "list" -> { finish(); lists.addLast(value.toLongOrNull() ?: -1) }
            "/list" -> { finish(); lists.removeLast() }
            "item" -> {
                finish()
                val n = lists.last()
                marker = if (n < 0) "•" else "$n."
                if (n >= 0) lists[lists.lastIndex] = n + 1
            }
            "task" -> marker = value
            "fence" -> { finish(); language = value }
            "source" -> {
                text.append(value)
                finish(if (!expanded && language == "sb-query") Kind.Query else Kind.Code, language)
            }
            "rule" -> { finish(); finish(Kind.Rule) }
            "anchor" -> anchors[value] = blocks.size
            "web" -> { finish(); finish(Kind.Web, value) }
            "table" -> { finish(); table++ }
            "header", "row" -> {
                row = mutableListOf()
                header = key == "header"
            }
            "/cell" -> {
                row?.add(text.toAnnotatedString())
                text = AnnotatedString.Builder()
            }
            "/row" -> finish(if (header) Kind.Header else Kind.Row)
            "footnote" -> {
                finish()
                anchors["fn-$value"] = blocks.size
                text.append("[$value]  ")
            }
            "reference" -> {
                val start = text.length
                text.append("[$value]")
                link(start, "#fn-$value")
                style(start, superscript)
            }
            "tag" -> begin("tag")
            "/tag" -> style(end("tag"), SpanStyle(color = colors.onSecondaryContainer, background = colors.secondaryContainer))
            "em", "strong", "strike" -> begin(key)
            "/em" -> style(end("em"), emphasis)
            "/strong" -> style(end("strong"), bold)
            "/strike" -> style(end("strike"), SpanStyle(textDecoration = TextDecoration.LineThrough))
            "math" -> text.appendFormula(value)
            "displayMath" -> {
                if (row != null || heading > 0 || links.isNotEmpty() || image != null) {
                    text.appendFormula(value)
                } else {
                    finish()
                    text.append(value.trim())
                    finish(Kind.Math)
                }
            }
            "code" -> {
                val start = text.length
                text.append(value)
                style(start, code)
            }
            "link" -> { begin("link"); links.addLast(value) }
            "/link" -> links.removeLastOrNull()?.let { link(end("link"), it) }
            "image" -> image = text.length to value
            "/image" -> {
                val (start, target) = image ?: return
                image = null
                if (row != null || links.isNotEmpty() || start > 0) {
                    if (start == text.length) text.append("Image")
                    if (links.isEmpty()) link(start, target)
                } else finish(Kind.Image, target)
            }
            "html" -> html(value)
        }
    }

    // Only interpret a small vocabulary of note markup. Never execute scripts.
    private fun html(raw: String) {
        if (raw.startsWith("<!--")) return
        var from = 0
        for (match in tagPattern.findAll(raw)) {
            text.append(raw.substring(from, match.range.first))
            from = match.range.last + 1
            val (slash, name, attrs) = match.destructured
            val tag = name.lowercase()
            val close = slash.isNotEmpty()
            val attributes = attrPattern.findAll(attrs).associate {
                it.groupValues[1].lowercase() to it.groupValues.drop(2).joinToString("")
            }
            attributes["id"]?.let { anchors[it] = blocks.size }
            when (tag) {
                "br" -> text.append("\n")
                "a" -> if (close) event("/link", "") else event("link", attributes["href"].orEmpty())
                "img" -> attributes["src"]?.let {
                    event("image", it)
                    text.append(attributes["alt"].orEmpty())
                    event("/image", "")
                }
                "span" -> if (!close) {
                    if ("data-todo" in attrs) {
                        if (marker == "•") marker = ""
                        text.append(when (attributes["data-status"]) {
                            "done" -> "☑  "
                            "cancelled" -> "⊘  "
                            else -> "☐  "
                        })
                    }
                    spans.addLast(attributes["class"].orEmpty())
                    begin("span")
                } else {
                    val start = end("span")
                    if (spans.removeLastOrNull() == "tag") {
                        style(start, SpanStyle(color = colors.onSecondaryContainer, background = colors.secondaryContainer))
                    }
                }
                "mark", "sup", "sub", "b", "strong", "i" -> if (!close) begin(tag) else {
                    style(end(tag), when (tag) {
                        "mark" -> SpanStyle(background = colors.tertiaryContainer, color = colors.onTertiaryContainer)
                        "sup" -> superscript
                        "sub" -> superscript.copy(baselineShift = BaselineShift.Subscript)
                        "i" -> emphasis
                        else -> bold
                    })
                }
                "p", "div", "tr" -> if (close) text.append("\n")
                "td", "th" -> if (close) text.append("  ")
            }
        }
        text.append(raw.substring(from))
    }

    private companion object {
        val tagPattern = Regex("""(?i)<(/?)([a-z0-9]+)\b([^>]*)>""")
        val attrPattern = Regex("""(?i)(?:^|\s)(id|href|src|alt|class|data-status)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))""")
    }
}
