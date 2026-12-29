package me.spreadzhao.sb

import android.content.Context
import android.os.Bundle
import android.os.SystemClock
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.text.SpanStyle
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.runBlocking

/** Results from real notebooks stay on the device. Only compare counts and digests. */
internal fun Context.checkSearch(folder: String?, report: Bundle) = runBlocking {
    val root = File(cacheDir, "search-fixture").apply { mkdirs() }
    val sample = """
        ---
        team: [{label: "Needle"}]
        ---
        # Intro

        ~~~sb-query
        printf 'One\n\nTwo\n\nThree\n'
        ~~~

        # Last

        Before **Target** after.
    """.trimIndent()
    try {
        File(root, "📘-ReadVolume.md").writeText(sample)
        val index = NotebookIndex(root.canonicalPath.encodeToByteArray())
        suspend fun find(q: String) = SearchResults(index.search(q)).hits.single()
        val path = find("rvl")
        check(path.pathText(SpanStyle()).spanStyles.size == 3)
        val yaml = find("needle")
        check(fieldName(yaml.field!!) == "team[0].label")
        val provider = ProviderNotes(listOf(Entry("📘-ReadVolume.md", "fixture", "text/markdown"))) {
            sample.encodeToByteArray()
        }
        val saf = NotebookIndex(provider.paths, provider)
        for (query in listOf("rvl", "target", "needle")) {
            check(saf.search(query).contentEquals(index.search(query)))
        }
        val body = find("target")
        val bytes = sample.encodeToByteArray()
        val intro = NoteBuilder(lightColorScheme(), {}, false).build(bytes, true, introOnly = true)
        check(intro.blocks.map { it.kind } == listOf(Kind.Property, Kind.Text))
        check(intro.blocks.last().text.text == "Intro")
        val plain = NoteBuilder(lightColorScheme(), {}, false).build(bytes, true, body)
        check(plain.blocks.first().property?.name == "team")
        val metadata = NoteBuilder(lightColorScheme(), {}, false).build(bytes, true, yaml)
        check(metadata.target == 0 && metadata.outline.first() == 1)
        check(plain.blocks[plain.target!!].text.text == "Before Target after.")
        val expanded = expandQueries(bytes, root, render = true, line = body.line)
        val rendered = NoteBuilder(lightColorScheme(), {}, true).build(expanded, true, body)
        check(rendered.blocks[rendered.target!!].text.text == "Before Target after.")
        check(rendered.target > plain.target)
        check(runCatching { index.search("x".repeat(257)) }.isFailure)
        check(SearchResults(index.search("   ")).total == 0)
    } finally {
        root.deleteRecursively()
    }
    if (folder != null) {
        val notebook = NotebookIndex(File(folder).canonicalPath.encodeToByteArray())
        repeat(2) { i ->
            val start = SystemClock.elapsedRealtime()
            notebook.search("", refresh = true)
            report.putLong("scan$i", SystemClock.elapsedRealtime() - start)
        }
        val queries = listOf("POSTS", "rvl", "RecyclerView", "Android", "日常", "kotlin", "sb-query",
            "2026-11-29", "a[i]", "NoMatch__42584", "中文", "compose", "a")
        queries.forEachIndexed { i, q ->
            val start = SystemClock.elapsedRealtime()
            val bytes = notebook.search(q)
            val elapsed = SystemClock.elapsedRealtime() - start
            val result = SearchResults(bytes)
            val hash = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
            report.putString("q$i", "${result.total},$elapsed,$hash")
        }
    }
    Native.clearSearch()
}
