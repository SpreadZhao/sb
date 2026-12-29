package me.spreadzhao.sb

import android.app.Instrumentation
import android.app.Presentation
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.SurfaceTexture
import android.hardware.display.DisplayManager
import android.os.*
import android.view.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.unit.dp
import androidx.core.graphics.createBitmap
import androidx.lifecycle.*
import androidx.savedstate.*
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

private class PreviewOwner : SavedStateRegistryOwner {
    override val lifecycle = LifecycleRegistry(this)
    val controller = SavedStateRegistryController.create(this)
    override val savedStateRegistry get() = controller.savedStateRegistry
}

/** Two real Android pointers on a private display. The green center must grow. */
internal fun Instrumentation.testPreview(report: Bundle, math: Boolean = false) {
    val texture = SurfaceTexture(false).apply { setDefaultBufferSize(1080, 1920) }
    val surface = Surface(texture)
    val display = targetContext.getSystemService(DisplayManager::class.java).createVirtualDisplay(
        "sb-preview-test", 1080, 1920, 420, surface, DisplayManager.VIRTUAL_DISPLAY_FLAG_PRESENTATION,
    )
    lateinit var dialog: Presentation
    lateinit var view: ComposeView
    lateinit var owner: PreviewOwner
    val picture = createBitmap(600, 600).apply {
        eraseColor(Color.BLUE)
        Canvas(this).drawRect(240f, 0f, 360f, 600f, Paint().apply { color = Color.GREEN })
    }
    fun capture(): Bitmap {
        val result = createBitmap(view.width, view.height)
        val ready = CountDownLatch(1)
        var code = -1
        PixelCopy.request(dialog.window!!, result, { code = it; ready.countDown() }, Handler(Looper.getMainLooper()))
        check(ready.await(3, TimeUnit.SECONDS) && code == PixelCopy.SUCCESS) { "PixelCopy $code" }
        return result
    }
    fun stripe(): Int {
        val bitmap = capture()
        return (0 until bitmap.width).count { Color.green(bitmap.getPixel(it, bitmap.height / 2)) > 200 }
    }
    try {
        runOnMainSync {
            dialog = Presentation(targetContext, display.display)
            owner = PreviewOwner()
            owner.controller.performRestore(null)
            val decor = dialog.window!!.decorView
            decor.setViewTreeLifecycleOwner(owner)
            decor.setViewTreeSavedStateRegistryOwner(owner)
            view = ComposeView(dialog.context)
            dialog.setContentView(view)
            view.setContent { PreviewImage(Picture.Ready("fixture.png", picture.asImageBitmap())) }
            dialog.show()
            owner.lifecycle.currentState = Lifecycle.State.RESUMED
        }
        waitForIdleSync()
        SystemClock.sleep(450)
        if (math) {
            testFormulaPage(view, report, ::capture)
            return
        }
        val before = stripe()
        report.putInt("before", before)
        val start = SystemClock.uptimeMillis()
        fun touch(action: Int, gap: Int, count: Int = 2) {
            val ids = Array(count) { MotionEvent.PointerProperties().apply {
                id = it
                toolType = MotionEvent.TOOL_TYPE_FINGER
            } }
            val points = Array(count) { MotionEvent.PointerCoords().apply {
                x = view.width / 2f + if (it == 0) -gap else gap
                y = view.height / 2f
                pressure = 1f
                size = 1f
            } }
            runOnMainSync {
                val event = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action, count, ids, points,
                    0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0)
                view.dispatchTouchEvent(event)
                event.recycle()
            }
            SystemClock.sleep(20)
        }
        val second = 1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT
        touch(MotionEvent.ACTION_DOWN, 80, 1)
        touch(MotionEvent.ACTION_POINTER_DOWN or second, 80)
        for (x in 100..320 step 20) touch(MotionEvent.ACTION_MOVE, x)
        touch(MotionEvent.ACTION_POINTER_UP or second, 320)
        touch(MotionEvent.ACTION_UP, 320, 1)
        SystemClock.sleep(350)
        val after = stripe()
        report.putInt("after", after)
        check(before > 0 && after > 2 * before) { "Pinch failed: $before → $after" }
        runOnMainSync {
            val source = """
                ---
                title: Android · Compose
                tags: [Android, Kotlin, Rust, 笔记, 仓库]
                created: 2026-12-28
                status: Active
                team: [{label: "Needle"}]
                url: https://example.org
                ---
                # Hello
            """.trimIndent()
            val note = NoteBuilder(androidx.compose.material3.lightColorScheme(), {}, false).build(source.encodeToByteArray(), true)
            view.setContent {
                MaterialTheme {
                    androidx.compose.material3.Surface(Modifier.fillMaxSize()) {
                        Column(Modifier.fillMaxWidth().padding(20.dp)) {
                            note.blocks.forEach { block ->
                                block.property?.let { PropertyRow(it, listOf("team", 0, "label"), 17) {} }
                            }
                            androidx.compose.material3.HorizontalDivider()
                            androidx.compose.material3.Text("Hello", style = MaterialTheme.typography.headlineMedium)
                        }
                    }
                }
            }
        }
        SystemClock.sleep(600)
        targetContext.cacheDir.resolve("properties.png").outputStream().use { capture().compress(Bitmap.CompressFormat.PNG, 100, it) }
    } finally {
        runOnMainSync {
            owner.lifecycle.currentState = Lifecycle.State.DESTROYED
            dialog.dismiss()
        }
        display.release()
        surface.release()
        texture.release()
    }
}
