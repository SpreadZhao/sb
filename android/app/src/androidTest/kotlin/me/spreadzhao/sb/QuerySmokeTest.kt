package me.spreadzhao.sb

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle
import android.os.Environment
import kotlinx.coroutines.runBlocking
import java.io.File
import android.os.SystemClock
import androidx.compose.material3.lightColorScheme
import java.security.MessageDigest

/** Headless device check. Optional repository scripts require an explicitly supplied digest. */
class QuerySmokeTest : Instrumentation() {
    private var preview = false
    private var math = false
    private var benchmark = false
    private var search = false
    private var table = false
    private var folder: String? = null

    private var note: String? = null
    private var digest: String? = null
    private var attachments: Bundle? = null

    override fun onCreate(arguments: Bundle?) {
        math = arguments?.getString("math") == "true"
        preview = arguments?.getString("preview") == "true"
        benchmark = arguments?.getString("benchmark") == "true"
        search = arguments?.getString("search") == "true"
        table = arguments?.getString("table") == "true"
        folder = arguments?.getString("folder")
        note = arguments?.getString("note")
        digest = arguments?.getString("sha256")
        attachments = arguments?.takeIf { it.getString("annex") == "true" }
        start()
    }

    override fun onStart() {
        val result = Bundle()
        try {
            if (preview || math) {
                testPreview(result, math)
                if (math && folder != null) {
                    check(Environment.isExternalStorageManager())
                    testNotebookMath(File(requireNotNull(folder)), result)
                }
                result.putString("status", "ok")
                finish(Activity.RESULT_OK, result)
                return
            }
            attachments?.let {
                runBlocking { attachmentSmokeTest(targetContext, it.getString("certificate")) }
                result.putString("status", "ok")
                finish(Activity.RESULT_OK, result)
                return
            }
            check(Environment.isExternalStorageManager()) { "Grant the debug app all files access first" }
            if (benchmark) {
                val dir = File(requireNotNull(folder))
                val bytes = File(dir, requireNotNull(note)).readBytes()
                fun hash(data: ByteArray) = MessageDigest.getInstance("SHA-256").digest(data).joinToString("") { "%02x".format(it) }
                check(hash(bytes) == digest)
                runBlocking { targetContext.clearQueryCache() }
                val command = bytes.decodeToString().lineSequence().first { it.startsWith("sb read --fields ") }
                    .substringBefore('|').trim()
                check(command.matches(Regex("""sb read --fields [a-z,]+ [a-zA-Z0-9./_-]+""")))
                val read = "~~~sb-query\n$command | wc -l\n~~~".encodeToByteArray()
                for (i in 0..3) {
                    val start = SystemClock.elapsedRealtime()
                    val output = runBlocking { targetContext.expandQueries(if (i < 2) read else bytes, dir) }
                    val elapsed = SystemClock.elapsedRealtime() - start
                    check("sb-query-error" !in output.decodeToString())
                    result.putLong(if (i < 2) "read$i" else "shell$i", elapsed)
                    if (i == 3) result.putString("digest", hash(output))
                }
                val start = SystemClock.elapsedRealtime()
                val events = runBlocking { targetContext.expandQueries(bytes, dir, render = true) }
                val step = SystemClock.elapsedRealtime()
                val rendered = NoteBuilder(lightColorScheme(), {}, true).build(events, true)
                result.putLong("jni", step - start)
                result.putLong("blocks", SystemClock.elapsedRealtime() - step)
                result.putInt("count", rendered.blocks.size)
                finish(Activity.RESULT_OK, result)
                return
            }
            if (search) {
                targetContext.checkSearch(folder, result)
                result.putString("status", "ok")
                finish(Activity.RESULT_OK, result)
                return
            }
            val root = File(targetContext.cacheDir, "test notes")
            root.mkdirs()
            File(root, "test.md").writeText("---\ntitle: 安卓\n---\n\n- [ ] test\n")
            fun expand(dir: File, script: String): String = runBlocking {
                val data = "~~~sb-query\n$script\n~~~".encodeToByteArray()
                targetContext.expandQueries(data, dir).decodeToString().trim()
            }
            val read = expand(root, """
                [[ -n "${"$"}BASH_VERSION" ]]
                sb read --fields path,meta,tasks . | jq -rs '.[0] | [.path,.meta.title,.tasks[0].text] | join(" ")'
                cat <(printf '%s' 'done')
            """.trimIndent())
            check(read == "test.md 安卓 test\ndone") { read }
            // Exercise the Android shared-storage reader. A file edit can leave
            // every directory unchanged, while an addition needs a fresh walk.
            val external = java.nio.file.Files.createTempDirectory(
                requireNotNull(targetContext.externalCacheDir).toPath(), "sb-index-",
            ).toFile()
            try {
                val nested = external.resolve("area").apply { mkdir() }
                val first = nested.resolve("first.md")
                fun fields() = expand(external, "sb read --fields path,meta,todos . | jq -r '[.path,.meta.title,(.todos|length)] | @tsv'")
                first.writeText("---\ntitle: One\n---\n")
                check(fields() == "area/first.md\tOne\t0")
                first.writeText("---\ntitle: Two\n---\n")
                check(fields() == "area/first.md\tTwo\t0")
                nested.resolve("next.md").writeText("---\ntitle: New\n---\n<span data-todo>Task</span>")
                check(fields() == "area/first.md\tTwo\t0\narea/next.md\tNew\t1")
                check(first.delete())
                check(fields() == "area/next.md\tNew\t1")
                result.putString("index", "ok")
            } finally {
                external.deleteRecursively()
            }
            check("sb-query-error" in expand(root, "false | true"))
            check(expand(root, "jq -nr 'now | strflocaltime(\"%Y\") | test(\"^[0-9]+$\")'") == "true")
            val task = "# A\n\n- <span data-todo id=\"anchor\" data-legacy-id=\"legacy\" data-task-id=\"task\">Item</span>"
            val anchors = NoteBuilder(lightColorScheme(), {}, false).build(task.encodeToByteArray(), true).anchors
            check(anchors["anchor"] == 1 && "task" !in anchors && "legacy" !in anchors)
            val sample = """
                ~~~sb-query
                cat <<'HTML'
                <div><a style="display:block;height:64px" href="../other.md#part">Open</a><button>Double</button><output>1</output></div>
                <script>document.querySelector('button').onclick=()=>document.querySelector('output').textContent*=2</script>
                HTML
                ~~~
            """.trimIndent()
            val events = runBlocking { targetContext.expandQueries(sample.encodeToByteArray(), root, render = true) }
            val block = NoteBuilder(lightColorScheme(), {}, true).build(events, true).blocks.single()
            check(block.kind == Kind.Web)
            testWidget(block.arg, result)
            folder?.let {
                val dir = File(it)
                val name = note
                if (name != null) {
                    val bytes = File(dir, name).readBytes()
                    val sha = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
                    check(sha == digest) { "Review the script and supply its SHA-256 before running" }
                    val start = SystemClock.elapsedRealtime()
                    val expanded = runBlocking { targetContext.expandQueries(bytes, dir, render = true) }
                    val text = expanded.decodeToString()
                    check("sb-query-error" !in text) { text.substringAfter("sb-query-error").take(180) }
                    val rendered = NoteBuilder(lightColorScheme(), {}, true).build(expanded, true)
                    result.putLong("elapsed_ms", SystemClock.elapsedRealtime() - start)
                    result.putInt("rows", rendered.blocks.count { it.kind == Kind.Row })
                    result.putInt("items", rendered.blocks.count { it.marker == "•" })
                    result.putInt("headings", rendered.outline.size)
                    result.putInt("widgets", rendered.blocks.count { it.kind == Kind.Web })
                    if (table) testWidget(rendered.blocks.single { it.kind == Kind.Web }.arg, result, true)
                    return@let
                }
                val count = expand(dir, "sb read --fields path,todos . | jq -rs '[length, ([.[].todos[]] | length)] | @csv'")
                check(count.matches(Regex("[0-9]+,[0-9]+"))) { count.take(240) }
                result.putString("notes,todos", count)
            }
            result.putString("status", "ok")
            finish(Activity.RESULT_OK, result)
        } catch (e: Throwable) {
            result.putString("failure", e.stackTraceToString().take(1200))
            finish(Activity.RESULT_CANCELED, result)
        }
    }
}
