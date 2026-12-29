package me.spreadzhao.sb

import android.os.Environment
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.FolderZip
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.*
import java.io.File

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AttachmentSheet(repo: Repository, folder: String, dismiss: () -> Unit) {
    val annex = repo.annex
    val context = LocalContext.current
    val view = LocalView.current
    val transfer by annex.status.collectAsState()
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) annex.importZip(uri)
    }
    val root = remember(repo.tree) { context.queryRoot(repo.tree) }
    val staged by produceState(false, transfer.active) {
        value = withContext(Dispatchers.IO) { annex.incoming?.isFile == true }
    }
    val dav = annex.dav
    var configured by remember(repo) { mutableStateOf(dav.configured(repo.tree)) }
    var edit by remember { mutableStateOf(false) }
    if (transfer.active) DisposableEffect(view) {
        val previous = view.keepScreenOn
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = previous }
    }

    ModalBottomSheet(
        onDismissRequest = dismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(24.dp, 0.dp, 24.dp, 32.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Attachments", style = MaterialTheme.typography.headlineSmall)
            Text("Verified files stay on this device. The original Git pointers stay in your notebook.",
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (transfer.text.isNotBlank()) {
                Surface(color = MaterialTheme.colorScheme.secondaryContainer, shape = MaterialTheme.shapes.large) {
                    Text(transfer.text, Modifier.fillMaxWidth().padding(16.dp))
                }
            }
            if (transfer.active) {
                val progress = transfer.progress
                if (progress == null) LinearProgressIndicator(Modifier.fillMaxWidth())
                else LinearProgressIndicator(progress = { progress }, modifier = Modifier.fillMaxWidth())
                OutlinedButton(onClick = annex::cancel) { Text("Stop") }
            } else {
                Button(onClick = {
                    if (staged) annex.importZip() else picker.launch(arrayOf("application/zip", "application/x-zip-compressed"))
                }, modifier = Modifier.fillMaxWidth()) {
                    Icon(Icons.Rounded.FolderZip, null)
                    Spacer(Modifier.width(10.dp))
                    Text(if (staged) "Import USB pack" else "Import offline ZIP")
                }
                if (staged) TextButton(onClick = { picker.launch(arrayOf("application/zip")) }) {
                    Text("Choose another ZIP")
                }
                if (root != null && Environment.isExternalStorageManager()) {
                    OutlinedButton(onClick = { annex.inspect(root, repo.tree, false) }, modifier = Modifier.fillMaxWidth()) {
                        Text("Verify notebook attachments")
                    }
                    if (configured) {
                        Button(onClick = { annex.inspect(root, repo.tree, true) }, modifier = Modifier.fillMaxWidth()) {
                            Text("Download missing attachments")
                        }
                        if (folder.isNotBlank()) {
                            OutlinedButton(onClick = { annex.inspect(File(root, folder), repo.tree, true) }) {
                                Text("Download /$folder")
                            }
                        }
                    }
                } else if (root != null) {
                    TextButton(onClick = { context.requestAllFiles() }) { Text("Allow local folder scans") }
                }
                if (dav.available) {
                    HorizontalDivider()
                    Text(if (configured) "WebDAV · Download on demand" else "WebDAV · Off",
                        style = MaterialTheme.typography.titleMedium)
                    TextButton(onClick = { edit = true }) { Text("Set up WebDAV") }
                    if (configured) TextButton(onClick = {
                        dav.forget(repo.tree)
                        configured = false
                    }) { Text("Disconnect") }
                }
            }
        }
    }
    if (edit) WebDavDialog(repo, { edit = false }) {
        configured = true
        annex.revision.value++
        edit = false
    }
}

@Composable
private fun WebDavDialog(repo: Repository, close: () -> Unit, saved: () -> Unit) {
    val scope = rememberCoroutineScope()
    var endpoint by remember { mutableStateOf("") }
    var user by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var error by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = close, title = { Text("WebDAV") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Enter the HTTPS folder containing the annex keys. Use a read-only account. Missing attachments download when opened.")
                OutlinedTextField(endpoint, { endpoint = it }, label = { Text("Folder URL") },
                    singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri))
                OutlinedTextField(user, { user = it }, label = { Text("Username") }, singleLine = true)
                OutlinedTextField(password, { password = it }, label = { Text("Password") },
                    singleLine = true, visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password))
                if (error) Text("Check the HTTPS address and credentials.", color = MaterialTheme.colorScheme.error)
            }
        },
        confirmButton = {
            TextButton(enabled = endpoint.isNotBlank() && !saving, onClick = {
                saving = true
                scope.launch {
                    try {
                        withContext(Dispatchers.IO) { repo.annex.dav.configure(repo.tree, endpoint, user, password) }
                        saved()
                    } catch (e: CancellationException) {
                        throw e
                    } catch (_: Exception) {
                        error = true
                    } finally {
                        saving = false
                    }
                }
            }) { Text("Save") }
        },
        dismissButton = { TextButton(onClick = close) { Text("Cancel") } },
    )
}
