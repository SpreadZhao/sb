package me.spreadzhao.sb

import android.app.Application
import android.net.Uri
import android.os.Environment
import android.os.SystemClock
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.zip.ZipInputStream

/** Only Rust-validated SHA256E keys can become filenames or WebDAV path components. */
internal class AnnexKey private constructor(val name: String) {
    val size = name.substringAfter("SHA256E-s").substringBefore("--").toLong()
    val hash = name.substringAfter("--").take(64)

    companion object {
        fun fromName(name: String): AnnexKey {
            val checked = Native.annexKey(name.encodeToByteArray()).decodeToString()
            if (checked.isBlank() || checked != name) throw IOException("Invalid attachment key")
            return AnnexKey(checked)
        }

        fun fromPointer(stream: InputStream): AnnexKey? {
            val bytes = ByteArray(1025)
            var used = 0
            while (used < bytes.size) {
                val n = stream.read(bytes, used, bytes.size - used)
                if (n < 0) break
                used += n
            }
            if (used == 0 || used == bytes.size || bytes[0] != '.'.code.toByte()) return null
            return Native.annexKey(bytes.copyOf(used)).decodeToString().takeIf { it.isNotEmpty() }?.let(::AnnexKey)
        }
    }
}

internal data class Transfer(val text: String = "", val active: Boolean = false, val progress: Float? = null)

/** Private persistent store. Repo paths remain ordinary Git pointers. */
internal class Annex(application: Application) : AndroidViewModel(application) {
    private val base = File(application.filesDir, "annex")
    private val locks = Array(32) { Mutex() }
    private var job: Job? = null
    val dav = WebDav(application)
    val status = MutableStateFlow(Transfer())
    val revision = MutableStateFlow(0)
    val incoming: File? get() = getApplication<Application>().getExternalFilesDir(null)?.let {
        File(it, "attachments.zip")
    }

    private fun local(key: AnnexKey) = File(File(base, key.hash.take(2)), key.name)

    private class Damaged(key: AnnexKey) : IOException("Attachment verification failed · ${key.hash.take(10)}")

    private suspend fun copyVerified(
        key: AnnexKey, source: InputStream, output: OutputStream?, buffer: ByteArray,
    ) {
        val digest = MessageDigest.getInstance("SHA-256")
        var total = 0L
        while (true) {
            currentCoroutineContext().ensureActive()
            val n = source.read(buffer)
            if (n < 0) break
            total += n
            if (total > key.size) throw Damaged(key)
            digest.update(buffer, 0, n)
            output?.write(buffer, 0, n)
        }
        val hash = digest.digest()
        if (total != key.size || hash.indices.any { i ->
                hash[i].toInt() and 255 != key.hash.substring(i * 2, i * 2 + 2).toInt(16)
            }) throw Damaged(key)
    }

    private suspend fun save(key: AnnexKey, input: InputStream, buffer: ByteArray): File {
        val dest = local(key)
        val dir = requireNotNull(dest.parentFile)
        dir.mkdirs()
        val partial = File.createTempFile("import", ".part", dir)
        try {
            partial.outputStream().use { copyVerified(key, input, it, buffer) }
            if (!partial.renameTo(dest)) throw IOException("Could not store attachment")
            return dest
        } finally {
            partial.delete()
        }
    }

    suspend fun resolve(key: AnnexKey, tree: Uri): File {
        val dest = local(key)
        if (dest.isFile && dest.length() == key.size) return dest
        return locks[key.hashCodeIndex()].withLock {
            if (dest.isFile && dest.length() == key.size) return@withLock dest
            dav.fetch(tree, key) { save(key, it, ByteArray(65536)) }
        }
    }

    private fun AnnexKey.hashCodeIndex() = hash.hashCode() and (locks.size - 1)

    private fun start(title: String, work: suspend () -> String) {
        if (job?.isActive == true) return
        status.value = Transfer(title, true)
        job = viewModelScope.launch {
            status.value = try {
                Transfer(withContext(Dispatchers.IO) { work() })
            } catch (e: CancellationException) {
                Transfer("Stopped · Verified attachments are still available")
            } catch (e: Exception) {
                Transfer(e.message ?: "Attachment operation failed")
            } finally {
                revision.value++
            }
        }
    }

    fun cancel() = job?.cancel()

    fun importZip(uri: Uri? = null) = start("Opening attachment pack…") {
        val source = if (uri == null) incoming?.inputStream()
            else getApplication<Application>().contentResolver.openInputStream(uri)
        val buffer = ByteArray(128 * 1024)
        var count = 0
        var total = 0L
        var update = 0L
        val seen = HashSet<String>()
        ZipInputStream((source ?: throw IOException("Cannot open attachment pack")).buffered(262144)).use { zip ->
            while (true) {
                currentCoroutineContext().ensureActive()
                val entry = zip.nextEntry ?: break
                val key = AnnexKey.fromName(entry.name)
                if (entry.size != key.size || entry.method != java.util.zip.ZipEntry.STORED || !seen.add(key.name)) {
                    throw IOException("Expected a unique, uncompressed annex object with matching length")
                }
                locks[key.hashCodeIndex()].withLock { save(key, zip, buffer) }
                zip.closeEntry()
                count++
                total += key.size
                if (SystemClock.uptimeMillis() >= update) {
                    status.value = Transfer("Importing · $count files · ${total / 1048576} MiB", true)
                    update = SystemClock.uptimeMillis() + 150
                }
            }
        }
        if (count == 0) throw IOException("Empty attachment pack")
        "Imported $count verified files · ${total / 1048576} MiB"
    }

    fun inspect(root: File, tree: Uri, download: Boolean) = start("Finding attachment pointers…") {
        if (!Environment.isExternalStorageManager() || !root.isDirectory) {
            throw IOException("Local folder scanning needs all files access")
        }
        checkObjects(root, tree, download)
    }

    internal suspend fun checkObjects(root: File, tree: Uri, download: Boolean): String {
        val keys = Native.annexScan(root.canonicalPath.encodeToByteArray()).decodeToString()
            .lineSequence().filter { it.isNotEmpty() }.toList()
        val buffer = ByteArray(128 * 1024)
        var ok = 0
        var missing = 0
        var invalid = 0
        var update = 0L
        for ((i, name) in keys.withIndex()) {
            currentCoroutineContext().ensureActive()
            val key = AnnexKey.fromName(name)
            val file = local(key)
            locks[key.hashCodeIndex()].withLock {
                val exists = file.isFile
                val valid = exists && try {
                    file.inputStream().use { copyVerified(key, it, null, buffer) }
                    true
                } catch (_: Damaged) {
                    false
                }
                when {
                    valid -> ok++
                    download -> try {
                        dav.fetch(tree, key) { save(key, it, buffer) }
                        ok++
                    } catch (_: WebDav.Missing) {
                        if (exists) invalid++ else missing++
                    } catch (_: Damaged) {
                        invalid++
                    }
                    exists -> invalid++
                    else -> missing++
                }
            }
            if (SystemClock.uptimeMillis() >= update) {
                val action = if (download) "Syncing" else "Verifying"
                status.value = Transfer("$action · ${i + 1} / ${keys.size}", true, (i + 1f) / keys.size)
                update = SystemClock.uptimeMillis() + 150
            }
        }
        val label = if (download) "available" else "verified"
        return "$ok $label · $missing missing · $invalid damaged"
    }
}
