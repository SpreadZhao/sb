package me.spreadzhao.sb

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.os.Build
import android.os.Bundle
import android.os.Environment
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.viewModels
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.edit
import androidx.core.net.toUri
import kotlinx.coroutines.*
import org.json.JSONArray
import java.io.IOException

class MainActivity : ComponentActivity() {
    private val annex by viewModels<Annex>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            val dark = isSystemInDarkTheme()
            val colors = remember(dark) {
                when {
                    Build.VERSION.SDK_INT >= 31 && dark -> dynamicDarkColorScheme(this)
                    Build.VERSION.SDK_INT >= 31 -> dynamicLightColorScheme(this)
                    dark -> darkColorScheme()
                    else -> lightColorScheme()
                }
            }
            MaterialTheme(colorScheme = colors) { Reader(annex) }
        }
    }
}

private const val READ = Intent.FLAG_GRANT_READ_URI_PERMISSION

internal class Page(
    val path: String,
    initialQuery: String? = null,
    var fragment: String? = null,
    var index: Int = 0,
    var offset: Int = 0,
    val hit: SearchHit? = null,
) {
    var query by mutableStateOf(initialQuery)
    var showHit = hit != null
}

/** History retains locations and positions, never decoded notes or bitmaps. */
internal class History private constructor(pages: List<Page>) {
    constructor() : this(listOf(Page("")))

    private val stack = pages.toMutableList()
    var page by mutableStateOf(stack.last())
        private set
    var scroll by mutableStateOf(LazyListState(page.index, page.offset))
        private set
    val canGoBack get() = stack.size > 1

    private fun savePosition() {
        page.index = scroll.firstVisibleItemIndex
        page.offset = scroll.firstVisibleItemScrollOffset
    }

    private fun showLast() {
        page = stack.last()
        scroll = LazyListState(page.index, page.offset)
    }

    fun open(next: Page) {
        savePosition()
        stack.add(next)
        showLast()
    }

    fun back() {
        if (canGoBack) {
            stack.removeAt(stack.lastIndex)
            showLast()
        }
    }

    fun home() {
        stack.clear()
        stack.add(Page(""))
        showLast()
    }

    companion object {
        val saver = Saver<History, Bundle>(
            save = { history ->
                history.savePosition()
                Bundle().apply {
                    history.stack.forEachIndexed { i, page ->
                        putBundle(i.toString(), Bundle().apply {
                            putString("path", page.path)
                            putString("query", page.query)
                            putString("fragment", page.fragment)
                            putInt("index", page.index)
                            putInt("offset", page.offset)
                            putString("hit", page.hit?.json)
                            putBoolean("showHit", page.showHit)
                        })
                    }
                }
            },
            restore = { state ->
                History(List(state.size()) { i ->
                    val item = state.getBundle(i.toString())!!
                    Page(item.getString("path", ""), item.getString("query"), item.getString("fragment"),
                        item.getInt("index"), item.getInt("offset"), item.getString("hit")?.let(::SearchHit)).apply { showHit = item.getBoolean("showHit") }
                })
            },
        )
    }
}

internal sealed interface Content {
    data object Loading : Content
    data object Image : Content
    data object Querying : Content
    data class Folder(val entries: List<Entry>) : Content
    data class Article(val note: Note, val pending: Boolean = false) : Content
    data class Error(val message: String) : Content
}

private fun Context.message(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

private fun Context.launch(intent: Intent) {
    try {
        startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        message("No app can open this link")
    } catch (_: SecurityException) {
        message("Unable to open attachment")
    }
}

private fun SharedPreferences.recent(): List<String> {
    val array = runCatching { JSONArray(getString("recent", "[]")) }.getOrNull() ?: return emptyList()
    return List(array.length()) { array.optString(it) }
}

@Composable
private fun Reader(annex: Annex) {
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("reader", Context.MODE_PRIVATE) }
    // Installing the optional network build changes what scripts can access.
    val trustKey = if (annex.dav.available) "trustedOnlineTree" else "trustedTree"
    val resolver = context.contentResolver
    var tree by remember { mutableStateOf(prefs.getString("tree", null)?.toUri()) }
    var revision by remember { mutableIntStateOf(0) }
    var size by remember { mutableIntStateOf(prefs.getInt("font", 17)) }
    var recent by remember { mutableStateOf(prefs.recent()) }
    var allFiles by remember { mutableStateOf(Environment.isExternalStorageManager()) }
    var trustedTree by remember { mutableStateOf(prefs.getString(trustKey, null)) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val scope = rememberCoroutineScope()
    DisposableEffect(lifecycle) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                allFiles = Environment.isExternalStorageManager()
                if (!allFiles && trustedTree != null) {
                    prefs.edit { remove("trustedTree"); remove("trustedOnlineTree") }
                    trustedTree = null
                    scope.launch { context.clearQueryCache() }
                }
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    val history = rememberSaveable(saver = History.saver) { History() }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { selected ->
        if (selected == null) return@rememberLauncherForActivityResult
        try {
            resolver.takePersistableUriPermission(selected, READ)
        } catch (_: SecurityException) {
            context.message("Could not keep read access to this folder")
            return@rememberLauncherForActivityResult
        }
        tree?.takeIf { it != selected }?.let { previous ->
            annex.cancel()
            runCatching { resolver.releasePersistableUriPermission(previous, READ) }
            prefs.edit { remove("recent"); remove("trustedTree"); remove("trustedOnlineTree") }
            trustedTree = null
            scope.launch { context.clearQueryCache() }
            recent = emptyList()
        }
        prefs.edit { putString("tree", selected.toString()) }
        tree = selected
        revision++
        history.home()
    }
    val choose = { picker.launch(tree) }
    val repo = remember(tree, revision) { tree?.let { Repository(context.applicationContext, it, annex) } }
    if (repo == null) {
        Welcome(choose)
        return
    }
    LaunchedEffect(repo, allFiles) { withContext(Dispatchers.IO) { Native.clearSearch() } }
    val root = remember(repo.tree) { context.queryRoot(repo.tree) }
    val trusted = allFiles && root != null && trustedTree == repo.tree.toString()
    var queryDialog by rememberSaveable(repo.tree) { mutableStateOf(false) }
    if (queryDialog) {
        QueryDialog(root, trusted, allFiles, { queryDialog = false }, { context.requestAllFiles() }) { enable ->
            trustedTree = if (enable) repo.tree.toString() else null
            prefs.edit { putString(trustKey, trustedTree) }
            if (!enable) scope.launch { context.clearQueryCache() }
            queryDialog = false
        }
    }
    val page = history.page
    BackHandler(history.canGoBack) { history.back() }
    if (page.query != null) {
        NotebookSearch(repo, history, root?.takeIf { allFiles })
        return
    }

    val colors = MaterialTheme.colorScheme
    var content by remember(page, repo, trusted) { mutableStateOf<Content>(Content.Loading) }
    val follow: (String) -> Unit = remember(page, repo, trusted) {
        { href ->
            val uri = href.toUri()
            when (uri.scheme?.lowercase()) {
                "http", "https", "mailto" -> context.launch(Intent(Intent.ACTION_VIEW, uri))
                else -> try {
                    val path = Repository.resolve(page.path, uri)
                    val article = content as? Content.Article
                    if (path == page.path && article != null) {
                        val fragment = uri.fragment
                        val index = if (fragment.isNullOrEmpty()) 0 else article.note.anchors[fragment]
                        if (index == null) context.message("Anchor not found")
                        else scope.launch { history.scroll.scrollToItem(index) }
                    } else history.open(Page(path, fragment = uri.fragment))
                } catch (e: IOException) {
                    context.message(e.message ?: "Invalid link")
                }
            }
        }
    }

    LaunchedEffect(page, repo, colors, trusted) {
        try {
            val file = withContext(Dispatchers.IO) { repo.find(page.path) }
            when {
                file.folder -> content = Content.Folder(withContext(Dispatchers.IO) { repo.list(file) })
                file.image -> content = Content.Image
                file.text -> {
                    val data = withContext(Dispatchers.IO) { repo.read(file) }
                    val execute = trusted && file.markdown && withContext(Dispatchers.Default) {
                        data.decodeToString().contains("sb-query")
                    }
                    val expanded = if (execute) coroutineScope {
                        content = Content.Querying
                        val output = async {
                            context.expandQueries(data, requireNotNull(root), render = true, line = page.hit?.line ?: 0)
                        }
                        // Show the static beginning while Bash runs. A shortened list would
                        // reset a restored scroll position or an incoming search target.
                        if (page.hit == null && page.fragment == null && history.scroll.firstVisibleItemIndex == 0 &&
                            history.scroll.firstVisibleItemScrollOffset == 0 && data.size <= 256 * 1024) {
                            val intro = withContext(Dispatchers.Default) {
                                NoteBuilder(colors, follow, false).build(data, true, introOnly = true)
                            }
                            if (!output.isCompleted && intro.blocks.isNotEmpty()) {
                                content = Content.Article(intro, pending = true)
                            }
                        }
                        output.await()
                    } else data
                    val note = withContext(Dispatchers.Default) {
                        NoteBuilder(colors, follow, execute).build(expanded, file.markdown, page.hit)
                    }
                    if (page.showHit) {
                        note.target?.let { history.scroll.requestScrollToItem(it) }
                        page.showHit = false
                    }
                    page.fragment?.let {
                        val index = note.anchors[it]
                        if (index != null) history.scroll.requestScrollToItem(index)
                        else if (it.isNotEmpty()) context.message("Anchor not found")
                        page.fragment = null
                    }
                    content = Content.Article(note)
                    recent = (listOf(file.path) + recent).distinct().take(4)
                    prefs.edit { putString("recent", JSONArray(recent).toString()) }
                }
                else -> {
                    val attachment = withContext(Dispatchers.IO) { repo.attachment(file) }
                    history.back()
                    context.launch(Intent(Intent.ACTION_VIEW).setDataAndType(attachment, file.mime).addFlags(READ))
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            content = Content.Error(e.message ?: "Could not read this location")
        }
    }

    val widgets = remember(repo, trusted, colors) { QueryWidgets() }
    DisposableEffect(widgets) { onDispose(widgets::close) }
    LaunchedEffect(page) { if (!history.canGoBack) widgets.clear() }
    key(page, repo) {
        ReaderScreen(
            repo, history, content, recent, size, follow, widgets,
            pick = choose,
            queries = { queryDialog = true },
            refresh = {
                scope.launch {
                    context.clearQueryCache()
                    revision++
                }
            },
            setSize = {
                size = it
                prefs.edit { putInt("font", it) }
            },
        )
    }
}
