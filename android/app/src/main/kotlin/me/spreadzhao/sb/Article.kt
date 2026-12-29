package me.spreadzhao.sb

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.BrokenImage
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import java.io.IOException

@Composable
internal fun Article(
    repo: Repository,
    path: String,
    note: Note,
    scroll: LazyListState,
    size: Int,
    follow: (String) -> Unit,
    queries: () -> Unit,
    widgets: QueryWidgets,
    page: Page,
    cancel: (() -> Unit)?,
) {
    if (note.blocks.isEmpty()) {
        Text("Empty note")
        return
    }
    val tableOffsets = remember(note) { mutableMapOf<Int, ScrollState>() }
    var preview by remember { mutableStateOf<Picture.Ready?>(null) }
    preview?.let { ImagePreview(repo, it.path, it) { preview = null } }
    SelectionContainer {
        LazyColumn(
            state = scroll,
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(start = 20.dp, top = 8.dp, end = 20.dp, bottom = 64.dp),
        ) {
            itemsIndexed(note.blocks, contentType = { _, b -> b.kind }) { index, block ->
                when (block.kind) {
                    Kind.Property -> {
                        if (index == 0) HorizontalDivider()
                        PropertyRow(requireNotNull(block.property), page.hit?.field, size, follow)
                        if (note.blocks.getOrNull(index + 1)?.kind != Kind.Property) {
                            HorizontalDivider(Modifier.padding(top = 4.dp))
                        }
                    }
                    Kind.Text -> Paragraph(block, size)
                    Kind.Web -> InteractiveQuery(widgets, page, index, block.arg, size, follow)
                    Kind.Math -> DisplayFormula(block, size)
                    Kind.Code -> CodeBlock(block, size)
                    Kind.Query -> QueryBlock(block, follow, queries)
                    Kind.Rule -> HorizontalDivider(Modifier.padding(vertical = 16.dp))
                    Kind.Image -> NoteImage(repo, path, block) { preview = it }
                    Kind.Header, Kind.Row -> TableRow(
                        block, size, tableOffsets.getOrPut(block.table) { ScrollState(0) }
                    )
                }
            }
            if (cancel != null) item { RunningQueries(cancel) }
        }
    }
}

@Composable
internal fun RunningQueries(cancel: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        CircularProgressIndicator(Modifier.padding(horizontal = 12.dp).size(24.dp), strokeWidth = 2.dp)
        Text("Running queries…", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        TextButton(onClick = cancel) { Text("Cancel") }
    }
}

@Composable
private fun Paragraph(block: Block, size: Int) {
    val colors = MaterialTheme.colorScheme
    val typography = MaterialTheme.typography
    val heading = block.heading > 0
    val style = when (block.heading) {
        0 -> typography.bodyLarge.copy(fontSize = size.sp, lineHeight = (size * 1.55f).sp)
        1 -> typography.headlineMedium
        2 -> typography.headlineSmall
        3 -> typography.titleLarge
        else -> typography.titleMedium
    }
    val spacing = if (heading) 18.dp else if (block.marker.isEmpty()) 8.dp else 5.dp
    val background = if (block.quote) {
        Modifier.background(colors.surfaceContainer, MaterialTheme.shapes.medium).padding(16.dp, 12.dp)
    } else Modifier
    Row(
        Modifier.fillMaxWidth()
            .padding(start = (block.indent.coerceAtMost(4) * 14).dp, top = spacing, bottom = 6.dp)
            .then(background),
    ) {
        if (block.marker.isNotEmpty()) {
            Text(block.marker, Modifier.padding(end = 10.dp), style = style, color = colors.primary)
        }
        FormulaText(
            block.text,
            if (heading) Modifier.semantics { heading() } else Modifier,
            style = style,
            fontWeight = if (heading) FontWeight.Medium else null,
            color = if (block.quote) colors.onSurfaceVariant else colors.onSurface,
        )
    }
}

@Composable
private fun CodeBlock(block: Block, size: Int) {
    Surface(
        modifier = Modifier.padding(vertical = 8.dp).fillMaxWidth(),
        shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Text(
            block.text, Modifier.horizontalScroll(rememberScrollState()).padding(16.dp),
            fontFamily = FontFamily.Monospace, fontSize = (size - 3).sp,
            lineHeight = (size + 4).sp, softWrap = false,
        )
    }
}

@Composable
private fun TableRow(block: Block, size: Int, offset: ScrollState) {
    val wide = block.cells.size > 3
    val header = block.kind == Kind.Header
    Row(
        Modifier.fillMaxWidth()
            .then(if (wide) Modifier.horizontalScroll(offset) else Modifier)
            .then(if (header) Modifier.background(MaterialTheme.colorScheme.surfaceContainerHigh) else Modifier),
    ) {
        block.cells.forEachIndexed { i, cell ->
            val width = if (wide) Modifier.width(160.dp)
                else Modifier.weight(if (block.cells.size == 2 && i == 0) 0.48f else 1f)
            FormulaText(
                cell, width.padding(10.dp, 14.dp),
                style = LocalTextStyle.current.copy(fontSize = (size - 1).sp, lineHeight = (size + 7).sp),
                fontWeight = if (header) FontWeight.Medium else null,
            )
        }
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
}

private val readPath = Regex("""(?m)^\s*sb read(?: --fields [\w,]+)? ['"]?([\w./-]+)['"]?\s*(?:\||$)""")

@Composable
private fun QueryBlock(block: Block, follow: (String) -> Unit, queries: () -> Unit) {
    val path = remember(block) { readPath.find(block.text.text)?.groupValues?.get(1) }
    var source by remember { mutableStateOf(false) }
    Column(Modifier.padding(vertical = 8.dp)) {
        Button(onClick = queries) { Text("Enable shell queries") }
        if (path != null) {
            FilledTonalButton(onClick = { follow("/$path") }) {
                Icon(Icons.Rounded.FolderOpen, null, Modifier.size(ButtonDefaults.IconSize))
                Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                Text("Browse /${if (path == ".") "" else path}")
            }
        }
        TextButton(onClick = { source = true }) { Text("Query not run · View source") }
    }
    if (source) {
        AlertDialog(
            onDismissRequest = { source = false },
            title = { Text("sb-query") },
            text = {
                SelectionContainer {
                    Text(block.text.text, Modifier.verticalScroll(rememberScrollState()), fontFamily = FontFamily.Monospace)
                }
            },
            confirmButton = { TextButton(onClick = { source = false }) { Text("Close") } },
        )
    }
}

@Composable
private fun NoteImage(repo: Repository, base: String, block: Block, open: (Picture.Ready) -> Unit) {
    val uri = remember(block.arg) { block.arg.toUri() }
    val label = block.text.text.ifBlank { uri.lastPathSegment ?: "Image" }
    val path = remember(base, uri) {
        try { Repository.resolve(base, uri) } catch (_: IOException) { null }
    }
    BoxWithConstraints(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        val width = with(LocalDensity.current) { maxWidth.roundToPx() }
        when (val picture = if (path == null) Picture.Label("Image unavailable") else picture(repo, path, width)) {
            Picture.Loading -> LinearProgressIndicator(Modifier.fillMaxWidth())
            is Picture.Ready -> Image(
                picture.bitmap, label,
                Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium)
                    .clickable(onClickLabel = "Preview image") { open(picture) },
                contentScale = ContentScale.FillWidth,
            )
            is Picture.Label -> ListItem(
                headlineContent = { Text(picture.text) },
                supportingContent = { Text(label) },
                leadingContent = { Icon(Icons.Rounded.BrokenImage, null) },
                modifier = Modifier.clip(MaterialTheme.shapes.medium),
                colors = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
            )
        }
    }
}
