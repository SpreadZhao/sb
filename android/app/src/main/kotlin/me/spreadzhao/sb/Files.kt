package me.spreadzhao.sb

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.InsertDriveFile
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.*

@Composable
private fun FileItem(
    path: String,
    icon: ImageVector,
    folder: Boolean,
    showParent: Boolean,
    modifier: Modifier = Modifier,
    open: () -> Unit,
) {
    val parent = Repository.parentPath(path)
    ListItem(
        modifier = modifier.clickable(onClick = open),
        colors = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
        headlineContent = {
            Text(path.substringAfterLast('/'), maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
        },
        supportingContent = if (showParent && parent.isNotEmpty()) {
            { Text(parent, maxLines = 1, overflow = TextOverflow.MiddleEllipsis) }
        } else null,
        leadingContent = {
            Icon(icon, null, tint = if (folder) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
        },
        trailingContent = if (folder) {
            { Icon(Icons.AutoMirrored.Rounded.KeyboardArrowRight, null) }
        } else null,
    )
}

private fun LazyListScope.group(
    title: String,
    count: Int,
    content: @Composable (Int, Modifier) -> Unit,
) {
    if (count == 0) return
    item(contentType = "section") {
        Text(
            title, Modifier.padding(start = 12.dp, top = 16.dp, bottom = 10.dp),
            style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary,
        )
    }
    items(count, contentType = { "file" }) { i ->
        val top = if (i == 0) 20.dp else 4.dp
        val bottom = if (i == count - 1) 20.dp else 4.dp
        content(i, Modifier.clip(RoundedCornerShape(top, top, bottom, bottom)))
    }
}

@Composable
internal fun FolderList(entries: List<Entry>, recent: List<String>, root: String?, history: History) {
    val (folders, files) = remember(entries) { entries.partition { it.folder } }
    if (entries.isEmpty() && recent.isEmpty()) {
        Text("No readable files in this folder")
        return
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize(), state = history.scroll,
        verticalArrangement = Arrangement.spacedBy(2.dp),
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 32.dp),
    ) {
        group("Recently read", recent.size) { i, modifier ->
            FileItem(recent[i], Icons.Rounded.History, false, true, modifier) { history.open(Page(recent[i])) }
        }
        group(if (root == null) "Folders" else "$root  /  Folders", folders.size) { i, modifier ->
            val entry = folders[i]
            FileItem(entry.path, Icons.Rounded.Folder, true, false, modifier) { history.open(Page(entry.path)) }
        }
        group("Files", files.size) { i, modifier ->
            val entry = files[i]
            FileItem(entry.path, fileIcon(entry), false, false, modifier) { history.open(Page(entry.path)) }
        }
    }
}

private fun fileIcon(entry: Entry) = when {
    entry.folder -> Icons.Rounded.Folder
    entry.text -> Icons.Rounded.Description
    entry.mime.startsWith("image/") -> Icons.Rounded.Image
    else -> Icons.AutoMirrored.Rounded.InsertDriveFile
}

@Composable
internal fun SearchInput(
    term: String,
    hint: String,
    onChange: (String) -> Unit,
    back: (() -> Unit)? = null,
) {
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    val surface = MaterialTheme.colorScheme.surfaceContainerHigh
    TextField(
        value = term, onValueChange = onChange,
        modifier = Modifier.fillMaxWidth().padding(16.dp, 8.dp).focusRequester(focus),
        singleLine = true, shape = MaterialTheme.shapes.extraLarge,
        colors = TextFieldDefaults.colors(
            focusedContainerColor = surface, unfocusedContainerColor = surface,
            focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
        ),
        placeholder = { Text(hint) },
        leadingIcon = {
            if (back == null) Icon(Icons.Rounded.Search, null)
            else Action(Icons.AutoMirrored.Rounded.ArrowBack, "Back", back)
        },
        trailingIcon = if (term.isEmpty()) null else {
            { Action(Icons.Rounded.Close, "Clear") { onChange("") } }
        },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { keyboard?.hide() }),
    )
    LaunchedEffect(Unit) { if (term.isEmpty()) focus.requestFocus() }
}

@Composable
internal fun FindInNote(note: Note, jump: (Int) -> Unit) {
    var term by rememberSaveable { mutableStateOf("") }
    val accent = MaterialTheme.colorScheme.primary
    val matches by produceState(emptyList<Pair<Int, AnnotatedString>>(), note, term) {
        val query = term.trim()
        value = if (query.isEmpty()) emptyList() else withContext(Dispatchers.Default) {
            note.blocks.mapIndexedNotNull { i, block ->
                ensureActive()
                val text = block.searchable
                val start = text.indexOf(query, ignoreCase = true)
                if (start < 0) return@mapIndexedNotNull null
                val from = (start - 18).coerceAtLeast(0)
                val to = (start + query.length + 30).coerceAtMost(text.length)
                i to buildAnnotatedString {
                    append(text.substring(from, to).replace('\n', ' '))
                    addStyle(SpanStyle(color = accent, fontWeight = FontWeight.Bold), start - from, start - from + query.length)
                }
            }
        }
    }
    SearchInput(term, "Search this note", { term = it })
    LazyColumn(Modifier.fillMaxWidth().fillMaxHeight(0.55f)) {
        if (term.isNotBlank() && matches.isEmpty()) item { Text("No matches", Modifier.padding(24.dp)) }
        items(matches) { (index, snippet) ->
            Text(snippet, Modifier.fillMaxWidth().clickable { jump(index) }.padding(24.dp, 14.dp))
        }
    }
}
