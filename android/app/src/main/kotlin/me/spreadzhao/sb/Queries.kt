package me.spreadzhao.sb

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.Settings
import android.system.Os
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.core.net.toUri
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runInterruptible
import java.io.File
import java.io.IOException

// Only the system external storage provider identifies local volumes this way.
// Never pass a cloud provider's document ID to a shell.
internal fun Context.queryRoot(tree: Uri): File? {
    if (tree.authority != "com.android.externalstorage.documents") return null
    val id = DocumentsContract.getTreeDocumentId(tree)
    val volume = id.substringBefore(':')
    val relative = id.substringAfter(':', "")
    if (relative.split('/').any { it == ".." || it == "." || it.isEmpty() }) return null
    val storage = getSystemService(android.os.storage.StorageManager::class.java)
    val base = storage.storageVolumes.firstOrNull {
        if (volume == "primary") it.isPrimary else it.uuid.equals(volume, ignoreCase = true)
    }?.directory ?: return null
    return File(base, relative)
}

// Keep the real binaries in the signed APK installation. Only PATH aliases live
// in private storage. An upgrade can change the native library directory.
@Synchronized
private fun Context.queryBin(): File {
    val bin = File(cacheDir, "query-bin")
    if (!bin.isDirectory && !bin.mkdirs()) throw IOException("Cannot prepare query tools")
    val records = File(bin, "records")
    records.mkdirs()
    var total = 0L
    records.listFiles()?.sortedByDescending { it.lastModified() }?.forEach {
        total += it.length()
        if (total > 24L * 1024 * 1024 || it.extension == "tmp") it.delete()
    }
    for (tool in listOf("sb", "jq", "bash")) {
        val executable = File(applicationInfo.nativeLibraryDir, "lib$tool.so")
        if (!executable.canExecute()) throw IOException("Missing query tool · $tool")
        val link = File(bin, tool)
        if (runCatching { Os.readlink(link.path) }.getOrNull() != executable.path) {
            link.delete()
            Os.symlink(executable.path, link.path)
        }
    }
    return bin
}

internal suspend fun Context.expandQueries(data: ByteArray, root: File, render: Boolean = false, line: Int = 0): ByteArray =
    runInterruptible(Dispatchers.IO) {
        if (!Environment.isExternalStorageManager()) throw IOException("All files access is required")
        if (!root.isDirectory) throw IOException("Notebook folder unavailable")
        Native.expand(data, root.path.encodeToByteArray(), queryBin().path.encodeToByteArray(), Thread.currentThread(), render, line)
    }

internal suspend fun Context.clearQueryCache() = kotlinx.coroutines.withContext(Dispatchers.IO) {
    File(cacheDir, "query-bin/records").listFiles()?.forEach { it.delete() }
}

internal fun Context.requestAllFiles() {
    val app = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, "package:$packageName".toUri())
    try {
        startActivity(app)
    } catch (_: ActivityNotFoundException) {
        startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
    }
}

@Composable
internal fun QueryDialog(
    root: File?,
    trusted: Boolean,
    allowed: Boolean,
    dismiss: () -> Unit,
    permission: () -> Unit,
    trust: (Boolean) -> Unit,
) {
    val online = LocalContext.current.checkSelfPermission(android.Manifest.permission.INTERNET) ==
        android.content.pm.PackageManager.PERMISSION_GRANTED
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text("Shell queries") },
        text = {
            Text(when {
                root == null -> "Choose a folder on local storage to run sb-query."
                trusted -> "Queries run automatically in ${root.path}. Interactive results can run inline JavaScript. Disable them to read notes without running scripts."
                else -> "Only trust a repository you control. Opening a note will run its sb-query blocks in Bash. Interactive results can run inline JavaScript. Scripts can read, change or delete files across shared storage, including files outside ${root.path}." +
                    (if (online) "\n\nScripts can also access the network in this build." else "") +
                    if (!allowed) "\n\nAllow all files access in Settings, then confirm trust here." else ""
            })
        },
        confirmButton = {
            when {
                root == null -> TextButton(onClick = dismiss) { Text("Close") }
                trusted -> TextButton(onClick = { trust(false) }) { Text("Disable queries") }
                !allowed -> Button(onClick = permission) { Text("Open settings") }
                else -> Button(onClick = { trust(true) }) { Text("Trust and run") }
            }
        },
        dismissButton = { if (root != null) TextButton(onClick = dismiss) { Text("Cancel") } },
    )
}
