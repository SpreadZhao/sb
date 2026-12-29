package me.spreadzhao.sb

import android.app.Instrumentation
import android.graphics.Bitmap
import android.os.Bundle
import android.os.SystemClock
import android.util.JsonReader
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.ratex.RaTeXEngine
import io.ratex.RaTeXFontLoader
import java.io.File

internal fun Instrumentation.testFormulaPage(view: ComposeView, report: Bundle, capture: () -> Bitmap) {
    val source = """
        设 §x^2+y^2=1§，则 §y=\sqrt{1-x^2}§。
        向量 §\mathbf{v}§ 与行内分数 §\frac{a}{b}§。

        §§x = \frac{-b\pm\sqrt{b^2-4ac}}{2a}§§

        §§A=\begin{bmatrix} 1&2&3 \\ 4&5&6 \\ 7&8&9 \end{bmatrix}§§

        §§\sum_{k=1}^n k = \frac{n(n+1)}{2}§§

        §§\text{均值} = \frac{1}{n}\sum_{i=1}^{n} x_i§§

        §§\int_{0}^{1} x^2\,dx = \frac{1}{3}§§

        §\badunknowncmd§ and `§not_math§`
    """.trimIndent().replace('§', '$')
    val note = NoteBuilder(lightColorScheme(), {}, false).build(source.encodeToByteArray(), true)
    check(note.blocks.count { it.kind == Kind.Math } == 5)
    check(note.blocks.first().text.getStringAnnotations("sb.math", 0, note.blocks.first().text.length).size == 4)
    val table = "|A|\n|---|\n|§x^2§|".replace('§', '$')
    val cells = NoteBuilder(lightColorScheme(), {}, false).build(table.encodeToByteArray(), true)
    check(cells.blocks.last().cells.single().getStringAnnotations("sb.math", 0, 3).size == 1)
    for (dark in listOf(false, true)) {
        runOnMainSync {
            view.setContent {
                MaterialTheme(colorScheme = if (dark) darkColorScheme() else lightColorScheme()) {
                    Surface(Modifier.fillMaxSize()) {
                        Column(Modifier.fillMaxWidth().padding(16.dp)) {
                            for (block in note.blocks) {
                                if (block.kind == Kind.Math) DisplayFormula(block, 17)
                                else FormulaText(block.text, style = MaterialTheme.typography.bodyLarge.copy(
                                    fontSize = 17.sp, lineHeight = 26.sp))
                            }
                        }
                    }
                }
            }
        }
        SystemClock.sleep(900)
        waitForIdleSync()
        val name = if (dark) "dark" else "light"
        targetContext.cacheDir.resolve("math-$name.png").outputStream().use { capture().compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
    report.putInt("display", 5)
}

// Use only the parser and typesetter. Never run a query or report note text.
internal fun testNotebookMath(root: File, report: Bundle) {
    var inline = 0
    var block = 0
    var fallback = 0
    var files = 0
    var missingFont = 0
    val layouts = mutableMapOf<Pair<Boolean, String>, Boolean>()
    for (file in root.walkTopDown().onEnter { !it.name.equals(".git", true) }) {
        if (!file.isFile || !file.extension.equals("md", true) || file.length() > 4L * 1024 * 1024) continue
        val bytes = file.readBytes()
        if ('$'.code.toByte() !in bytes) continue
        val previous = inline + block
        JsonReader(Native.parse(bytes, 0).inputStream().reader(Charsets.UTF_8)).use { reader ->
            reader.beginArray()
            while (reader.hasNext()) {
                val kind = reader.nextString()
                val tex = reader.nextString()
                if (kind != "math" && kind != "displayMath") continue
                val display = kind == "displayMath"
                if (display) block++ else inline++
                val ok = layouts.getOrPut(display to tex) {
                    try {
                        val list = RaTeXEngine.parseBlocking(tex, display)
                        if (list.items.any { it is io.ratex.DisplayItem.GlyphPath && RaTeXFontLoader.getTypeface(it.font) == null }) missingFont++
                        list.items.isNotEmpty() && list.width > 0 && list.height + list.depth > 0
                    } catch (_: Exception) { false }
                }
                if (!ok) fallback++
            }
            reader.endArray()
        }
        if (previous != inline + block) files++
    }
    report.putInt("files", files)
    report.putInt("inline", inline)
    report.putInt("display", block)
    report.putInt("unique", layouts.size)
    report.putInt("fallback", fallback)
    report.putInt("missingFonts", missingFont)
}
