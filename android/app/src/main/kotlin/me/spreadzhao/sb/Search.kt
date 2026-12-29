package me.spreadzhao.sb

import android.util.LruCache
import androidx.annotation.Keep
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.automirrored.rounded.Notes
import androidx.compose.material.icons.rounded.Sell
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException

internal class SearchHit(val json: String) {
    private val value = JSONObject(json)
    val path = value.getString("path")
    val kind = value.getString("kind")
    val field = value.optJSONArray("field")?.let { keys -> List(keys.length()) { keys.get(it) } }
    private val excerpt = value.optJSONObject("excerpt")
    val line = if (kind == "body") excerpt?.optInt("line") ?: 0 else 0
    private val marks = value.optJSONArray("marks")?.let { a -> List(a.length()) { a.getInt(it) } }.orEmpty()
    val matched = excerpt?.optString("matched").orEmpty()

    fun pathText(style: SpanStyle) = buildAnnotatedString {
        append(path)
        // Rust marks Unicode scalar positions. Compose indexes UTF-16 code units.
        var i = 0
        var offset = 0
        for (mark in marks) {
            offset = path.offsetByCodePoints(offset, mark - i)
            addStyle(style, offset, path.offsetByCodePoints(offset, 1))
            i = mark
        }
    }

    fun preview(style: SpanStyle) = buildAnnotatedString {
        val snippet = excerpt ?: return@buildAnnotatedString
        append(snippet.getString("before"))
        val start = length
        append(matched)
        addStyle(style, start, length)
        append(snippet.getString("after"))
    }
}

internal fun fieldName(path: List<Any>) = buildString {
    for (key in path) {
        if (key is Number) append("[$key]")
        else { if (isNotEmpty()) append("."); append(key.toString()) }
    }
}

internal class SearchResults(bytes: ByteArray) {
    val total: Int
    val hits: List<SearchHit>
    init {
        val result = JSONObject(bytes.decodeToString())
        total = result.getInt("total")
        val array = result.getJSONArray("hits")
        hits = List(array.length()) { SearchHit(array.getJSONObject(it).toString()) }
    }
}

/** For a folder grant without local path access, JNI asks for source only on a path miss. */
@Keep
internal class ProviderNotes(private val files: List<Entry>, private val read: (Entry) -> ByteArray) {
    val paths = JSONArray(files.map { it.path }).toString().encodeToByteArray()
    private val cache = object : LruCache<Int, ByteArray>(16 * 1024 * 1024) {
        override fun sizeOf(key: Int, value: ByteArray) = value.size
    }

    fun readNote(index: Int): ByteArray? = try {
        cache.get(index) ?: read(files[index]).also { cache.put(index, it) }
    } catch (_: IOException) {
        null
    }
}

internal class NotebookIndex(private val location: ByteArray, private val provider: ProviderNotes? = null) {
    suspend fun search(term: String, refresh: Boolean = false): ByteArray = runInterruptible(Dispatchers.IO) {
        try {
            Native.search(location, term.encodeToByteArray(), refresh, provider, Thread.currentThread())
        } finally {
            if (provider == null) scheduleRelease()
        }
    }

    // Match the lifetime of the process-wide JNI cache, including when the
    // user has already navigated away from the search screen.
    private companion object {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        var expiry: Job? = null

        @Synchronized
        fun scheduleRelease() {
            expiry?.cancel()
            expiry = scope.launch {
                delay(60_000)
                Native.clearSearch()
            }
        }
    }
}

@Composable
internal fun NotebookSearch(repo: Repository, history: History, root: File?) {
    val term = history.page.query.orEmpty()
    var revision by remember { mutableIntStateOf(0) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { revision++ }
    var index by remember(repo, root, revision) { mutableStateOf<NotebookIndex?>(null) }
    var error by remember(repo, root, revision) { mutableStateOf<String?>(null) }
    var results by remember(repo, root, revision, term) { mutableStateOf<SearchResults?>(null) }
    LaunchedEffect(repo, root, revision) {
        try {
            index = withContext(Dispatchers.IO) {
                repo.invalidateDirectories()
                if (root != null) {
                    NotebookIndex(root.canonicalPath.encodeToByteArray()).also { it.search("", refresh = true) }
                } else {
                    val provider = ProviderNotes(repo.searchFiles(), repo::read)
                    NotebookIndex(provider.paths, provider)
                }
            }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { error = e.message ?: "Cannot scan this notebook" }
    }
    LaunchedEffect(index, term) {
        val ready = index ?: return@LaunchedEffect
        error = null
        if (term.isBlank()) return@LaunchedEffect
        delay(170)
        try {
            val bytes = ready.search(term)
            results = withContext(Dispatchers.Default) { SearchResults(bytes) }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { error = e.message ?: "Search failed" }
    }
    Surface(Modifier.fillMaxSize()) {
        Column(Modifier.safeDrawingPadding().imePadding()) {
            SearchInput(term, "Search this notebook", {
                history.page.query = it
                history.scroll.requestScrollToItem(0)
            }, history::back)
            val found = results
            val busy = index == null || term.isNotBlank() && found == null
            if (busy && error == null) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (found == null || found.total == 0) {
                Column(Modifier.fillMaxWidth().padding(28.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(error ?: when {
                        term.isBlank() -> "Search filenames, paths, properties and note text"
                        index == null -> "Checking notebook files…"
                        busy -> "Searching…"
                        else -> "No matches"
                    }, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (!busy || error != null) TextButton(onClick = { revision++ }) { Text(if (error != null) "Retry" else "Refresh") }
                }
            } else {
                Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                    val count = if (found.total == 1) "1 result" else "${found.total} results"
                    Text(if (found.total > found.hits.size) "Top ${found.hits.size} of $count" else count,
                        Modifier.weight(1f), style = MaterialTheme.typography.labelLarge)
                    TextButton(onClick = { revision++ }) { Text("Refresh") }
                }
                LazyColumn(Modifier.fillMaxSize(), state = history.scroll, contentPadding = PaddingValues(bottom = 24.dp)) {
                    itemsIndexed(found.hits, key = { _, hit -> hit.path }) { i, hit ->
                        if (i != 0) HorizontalDivider(Modifier.padding(start = 56.dp))
                        HitRow(hit) { history.open(Page(hit.path, hit = hit.takeUnless { it.kind == "path" })) }
                    }
                }
            }
        }
    }
}

@Composable
private fun HitRow(hit: SearchHit, open: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val highlight = SpanStyle(color = colors.onPrimaryContainer, background = colors.primaryContainer,
        fontWeight = FontWeight.Bold)
    val icon = when (hit.kind) {
        "yaml" -> Icons.Rounded.Sell
        "body" -> Icons.AutoMirrored.Rounded.Notes
        else -> Icons.Rounded.Description
    }
    ListItem(
        modifier = Modifier.clickable(onClick = open),
        leadingContent = { Icon(icon, null, tint = colors.primary) },
        headlineContent = { Text(hit.pathText(highlight), maxLines = 3, overflow = TextOverflow.MiddleEllipsis) },
        supportingContent = if (hit.kind == "path") null else ({
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(hit.field?.let { "Property · ${fieldName(it)}" } ?: "Line ${hit.line}",
                    style = MaterialTheme.typography.labelMedium, color = colors.primary)
                Text(hit.preview(highlight), maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
        }),
    )
}
