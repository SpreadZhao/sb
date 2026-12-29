package me.spreadzhao.sb

import android.content.Context
import android.graphics.Canvas
import androidx.core.graphics.createBitmap
import androidx.core.content.FileProvider
import com.caverock.androidsvg.SVG
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.util.LruCache
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import org.json.JSONArray
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.URLConnection
import java.util.concurrent.ConcurrentHashMap
import kotlin.math.roundToInt

internal data class Entry(val path: String, val id: String, val mime: String) {
    val name = path.substringAfterLast('/')
    val folder = mime == Document.MIME_TYPE_DIR
    val markdown = name.endsWith(".md", ignoreCase = true)
    val text = markdown || name.endsWith(".txt", ignoreCase = true)
    val image = mime.startsWith("image/") || name.endsWith(".svg", ignoreCase = true)
    val readable = folder || text || image || mime.startsWith("audio/") ||
        mime.startsWith("video/") || mime == "application/pdf"
}

/** Document IDs are opaque. Resolve only names returned by the selected tree provider. */
internal class Repository(private val context: Context, val tree: Uri, val annex: Annex) {
    private val resolver = context.contentResolver
    private val root = Entry("", DocumentsContract.getTreeDocumentId(tree), Document.MIME_TYPE_DIR)
    val name = root.id.substringAfterLast('/').substringAfterLast(':')
    private val cache = ConcurrentHashMap<String, Directory>()
    private val bitmaps = object : LruCache<String, Bitmap>(12 * 1024 * 1024) {
        override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount
    }

    private class Directory(
        val entries: Map<String, Entry>,
        val visible: List<Entry>,
        val ignore: String,
        val git: List<List<String>>,
    )

    fun uri(file: Entry): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, file.id)

    private fun children(dir: Entry): Map<String, Entry> {
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, dir.id)
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)
        val entries = mutableMapOf<String, Entry>()
        val cursor = resolver.query(uri, columns, null, null, null) ?: throw IOException("Cannot read folder")
        cursor.use {
            while (it.moveToNext()) {
                val file = it.getString(1) ?: continue
                if (file.isEmpty() || '/' in file || file == "." || file == ".." || file.equals(".git", true)) continue
                val path = if (dir == root) file else "${dir.path}/$file"
                val mime = it.getString(2)?.takeUnless { type -> type == "application/octet-stream" }
                    ?: URLConnection.guessContentTypeFromName(file) ?: "application/octet-stream"
                entries[file] = Entry(path, it.getString(0), mime)
            }
        }
        return entries
    }

    private fun rules(file: Entry?) = if (file == null || file.folder) "" else read(file).decodeToString()

    // Keep ignored entries for direct links, including images under resources/.
    private fun directory(folder: Entry): Directory = cache.getOrPut(folder.path) {
        val entries = children(folder)
        val parent = if (folder == root) null else cache.getValue(parentPath(folder.path))
        val ignore = parent?.ignore ?: entries[".sb"]?.takeIf { it.folder }?.let {
            rules(children(it)["ignore"])
        }.orEmpty()
        val git = parent?.git.orEmpty().toMutableList()
        val local = rules(entries[".gitignore"])
        if (local.isNotEmpty()) git.add(listOf(folder.path, local))
        val files = entries.values.filter { it.name != ".sb" && it.name != ".gitignore" }
        val visible = if (ignore.isEmpty() && git.isEmpty()) files else {
            val paths = JSONArray()
            files.forEach { paths.put(JSONArray().put(it.path).put(it.folder)) }
            val args = JSONArray().put(ignore).put(JSONArray(git)).put(paths)
            val mask = Native.hidden(args.toString().encodeToByteArray())
            files.filterIndexed { i, _ -> mask[i] == 0.toByte() }
        }
        Directory(entries, visible.sortedWith(compareBy<Entry> { !it.folder }.thenBy(String.CASE_INSENSITIVE_ORDER) { it.name }), ignore, git)
    }

    fun find(path: String): Entry {
        var file = root
        if (path.isNotEmpty()) for (part in path.split('/')) {
            if (!file.folder) throw IOException("Invalid folder")
            file = directory(file).entries[part] ?: throw IOException("Not found · $path")
        }
        return file
    }

    fun list(folder: Entry) = directory(folder).visible.filter { it.readable }

    /** Search also includes non-Markdown files that can be opened externally. */
    suspend fun searchFiles(): List<Entry> {
        val queue = ArrayDeque<Entry>()
        val visited = mutableSetOf<String>()
        val files = mutableListOf<Entry>()
        queue.add(root)
        while (queue.isNotEmpty()) {
            currentCoroutineContext().ensureActive()
            val folder = queue.removeFirst()
            if (!visited.add(folder.id)) continue
            for (file in directory(folder).visible) {
                if (file.folder) queue.add(file) else files.add(file)
            }
        }
        return files
    }

    fun invalidateDirectories() = cache.clear()

    fun read(file: Entry): ByteArray {
        val stream = resolver.openInputStream(uri(file)) ?: throw IOException("Cannot open ${file.name}")
        return stream.use {
            val out = ByteArrayOutputStream()
            val buf = ByteArray(16384)
            while (true) {
                val n = it.read(buf)
                if (n < 0) break
                if (out.size() + n > 4 * 1024 * 1024) throw IOException("Text exceeds 4 MiB")
                out.write(buf, 0, n)
            }
            out.toByteArray()
        }
    }

    /** Public names stay in the checkout. Share only the resolved object, for reading. */
    suspend fun attachment(file: Entry): Uri {
        val public = uri(file)
        val pointer = resolver.openInputStream(public)?.use { AnnexKey.fromPointer(it) } ?: return public
        val cached = annex.resolve(pointer, tree)
        return FileProvider.getUriForFile(context, "${context.packageName}.attachments", cached, file.name)
    }

    private fun svg(uri: Uri, width: Int): Bitmap {
        SVG.setInternalEntitiesEnabled(false)
        val drawing = resolver.openInputStream(uri)?.use { SVG.getFromInputStream(it) }
            ?: throw IOException("Cannot open SVG")
        val aspect = drawing.documentAspectRatio.takeIf { it > 0f && it.isFinite() } ?: 1f
        val w = minOf(width, (aspect * 3200).roundToInt()).coerceAtLeast(1)
        val h = (w / aspect).roundToInt().coerceIn(1, 3200)
        drawing.setDocumentWidth("100%")
        drawing.setDocumentHeight("100%")
        return createBitmap(w, h).also { drawing.renderToCanvas(Canvas(it)) }
    }

    suspend fun image(path: String, width: Int): Bitmap {
        val key = "$width:$path"
        bitmaps.get(key)?.let { return it }
        val file = find(path)
        val resolved = attachment(file)
        val image = if (file.name.endsWith(".svg", ignoreCase = true)) svg(resolved, width)
        else ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver, resolved)) { decoder, info, _ ->
            val w = info.size.width
            val h = info.size.height
            val scale = minOf(1f, width.toFloat() / w, 3200f / h)
            decoder.setTargetSize((scale * w).roundToInt().coerceAtLeast(1), (scale * h).roundToInt().coerceAtLeast(1))
        }
        // A full-screen decode can exceed the cache and evict every inline image.
        if (image.allocationByteCount <= bitmaps.maxSize()) bitmaps.put(key, image)
        return image
    }

    companion object {
        fun parentPath(path: String) = path.substringBeforeLast('/', "")

        /** Uri.path is already decoded. Never pass the result to a filesystem API. */
        fun resolve(base: String, href: Uri): String {
            if (href.scheme != null || href.authority != null) throw IOException("Unsupported link")
            val path = href.path?.takeIf { it.isNotEmpty() } ?: return base
            var result = if (path.startsWith('/')) "" else parentPath(base)
            for (part in path.split('/')) {
                when {
                    part == "." || part.isEmpty() -> continue
                    part.equals(".git", true) || '\u0000' in part -> throw IOException("Invalid path")
                    part == ".." -> {
                        if (result.isEmpty()) throw IOException("Outside the notebook")
                        result = parentPath(result)
                    }
                    else -> result = if (result.isEmpty()) part else "$result/$part"
                }
            }
            return result
        }
    }
}
