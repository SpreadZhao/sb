package me.spreadzhao.sb

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.FormatListBulleted
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

@Composable
internal fun Welcome(choose: () -> Unit) {
    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.safeDrawingPadding().padding(32.dp),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Icon(Icons.Rounded.AutoStories, null, Modifier.size(72.dp), tint = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.height(28.dp))
            Text("Second Brain", style = MaterialTheme.typography.headlineLarge)
            Text(
                "Open a folder of Markdown notes.\nRead offline, directly from your files.",
                Modifier.padding(vertical = 16.dp), textAlign = TextAlign.Center,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Button(onClick = choose) {
                Icon(Icons.Rounded.FolderOpen, null, Modifier.size(ButtonDefaults.IconSize))
                Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                Text("Choose folder")
            }
        }
    }
}

private enum class Panel(val title: String) {
    Outline("Outline"), Size("Text size"), Find("Find in note")
}

@Composable
internal fun Action(icon: ImageVector, name: String, click: () -> Unit) {
    IconButton(onClick = click) { Icon(icon, name) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReaderScreen(
    repo: Repository,
    history: History,
    content: Content,
    recent: List<String>,
    size: Int,
    follow: (String) -> Unit,
    widgets: QueryWidgets,
    pick: () -> Unit,
    queries: () -> Unit,
    refresh: () -> Unit,
    setSize: (Int) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var menu by remember { mutableStateOf(false) }
    var attachments by remember { mutableStateOf(false) }
    var panel by remember { mutableStateOf<Panel?>(null) }
    val article = content as? Content.Article
    val note = article?.takeUnless { it.pending }?.note
    val path = history.page.path
    val root = path.isEmpty()
    val title = article?.note?.title?.takeIf { it.isNotBlank() }
        ?: if (root) "Second Brain" else path.substringAfterLast('/')
    val search = { history.open(Page("", initialQuery = "")) }
    val behavior = TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
    val scroll = history.scroll

    Scaffold(
        modifier = if (root) Modifier.nestedScroll(behavior.nestedScrollConnection) else Modifier,
        topBar = {
            val actions: @Composable RowScope.() -> Unit = {
                if (note != null) {
                    if (note.outline.isNotEmpty()) {
                        Action(Icons.AutoMirrored.Rounded.FormatListBulleted, "Outline") { panel = Panel.Outline }
                    }
                    Action(Icons.Rounded.Search, "Find in note") { panel = Panel.Find }
                } else Action(Icons.Rounded.Search, "Search notebook", search)
                Box {
                    Action(Icons.Rounded.MoreVert, "More") { menu = true }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        fun select(action: () -> Unit) {
                            menu = false
                            action()
                        }
                        if (note != null) {
                            MenuOption(Icons.Rounded.FormatSize, "Text size") { select { panel = Panel.Size } }
                            MenuOption(Icons.Rounded.Search, "Search notebook") { select(search) }
                            HorizontalDivider()
                        }
                        if (history.canGoBack) MenuOption(Icons.Rounded.Home, "Notebook home") { select(history::home) }
                        MenuOption(Icons.Rounded.AttachFile, "Attachments") { select { attachments = true } }
                        MenuOption(Icons.Rounded.Terminal, "Shell queries") { select(queries) }
                        MenuOption(Icons.Rounded.Refresh, "Refresh") { select(refresh) }
                        MenuOption(Icons.Rounded.FolderOpen, "Choose folder") { select(pick) }
                    }
                }
            }
            if (root && !history.canGoBack) {
                MediumTopAppBar(title = { Text(title) }, actions = actions, scrollBehavior = behavior)
            } else {
                TopAppBar(
                    title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    navigationIcon = { Action(Icons.AutoMirrored.Rounded.ArrowBack, "Back", history::back) },
                    actions = actions,
                )
            }
        },
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding).consumeWindowInsets(padding), contentAlignment = Alignment.Center) {
            when (content) {
                Content.Loading -> CircularProgressIndicator()
                Content.Image -> ImagePreview(repo, path, dismiss = history::back)
                Content.Querying -> RunningQueries(history::back)
                is Content.Error -> Column(Modifier.padding(28.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(content.message, textAlign = TextAlign.Center)
                    Spacer(Modifier.height(16.dp))
                    FilledTonalButton(onClick = refresh) { Text("Refresh") }
                    TextButton(onClick = pick) { Text("Choose folder") }
                }
                is Content.Folder -> FolderList(
                    content.entries, if (root) recent else emptyList(), if (root) repo.name else null, history
                )
                is Content.Article -> Article(repo, path, content.note, scroll, size, follow, queries,
                    widgets, history.page, if (content.pending) history::back else null)
            }
        }
    }

    if (attachments) {
        val folder = if (content is Content.Folder) path else Repository.parentPath(path)
        AttachmentSheet(repo, folder) { attachments = false }
    }
    val active = panel ?: return
    if (note == null) return
    val jump: (Int) -> Unit = { index ->
        panel = null
        scope.launch { scroll.scrollToItem(index) }
    }
    ModalBottomSheet(
        onDismissRequest = { panel = null },
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        Column(Modifier.fillMaxWidth().padding(bottom = 20.dp)) {
            Text(active.title, Modifier.padding(start = 24.dp, bottom = 12.dp), style = MaterialTheme.typography.headlineSmall)
            when (active) {
                Panel.Find -> FindInNote(note, jump)
                Panel.Outline -> LazyColumn {
                    val base = note.outline.minOfOrNull { note.blocks[it].heading } ?: 1
                    items(note.outline) { index ->
                        val block = note.blocks[index]
                        ListItem(
                            headlineContent = { Text(block.text.text) },
                            modifier = Modifier.clickable { jump(index) }.padding(start = (8 + (block.heading - base) * 16).dp),
                            colors = ListItemDefaults.colors(containerColor = androidx.compose.ui.graphics.Color.Transparent),
                        )
                    }
                }
                Panel.Size -> listOf("Small", "Default", "Large", "Extra large").forEachIndexed { i, label ->
                    val option = 15 + i * 2
                    Row(
                        Modifier.fillMaxWidth().clickable { setSize(option); panel = null }.padding(24.dp, 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(size == option, onClick = null)
                        Text(label, Modifier.padding(start = 18.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun MenuOption(icon: ImageVector, label: String, select: () -> Unit) {
    DropdownMenuItem(text = { Text(label) }, leadingIcon = { Icon(icon, null) }, onClick = select)
}
