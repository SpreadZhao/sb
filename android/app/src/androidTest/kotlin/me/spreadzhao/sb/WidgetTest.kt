package me.spreadzhao.sb

import android.app.Instrumentation
import android.app.Presentation
import android.graphics.SurfaceTexture
import android.hardware.display.DisplayManager
import android.os.Bundle
import android.os.SystemClock
import android.view.MotionEvent
import android.view.Surface
import android.widget.FrameLayout
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Render in a private presentation without navigating the user's foreground app. */
internal fun Instrumentation.testWidget(html: String, report: Bundle, table: Boolean = false) {
    val texture = SurfaceTexture(false).apply { setDefaultBufferSize(1080, 1920) }
    val surface = Surface(texture)
    val display = targetContext.getSystemService(DisplayManager::class.java).createVirtualDisplay(
        "sb-widget-test", 1080, 1920, 420, surface, DisplayManager.VIRTUAL_DISPLAY_FLAG_PRESENTATION,
    )
    lateinit var dialog: Presentation
    lateinit var view: QueryView
    val ready = CountDownLatch(1)
    val navigated = CountDownLatch(1)
    var link = ""
    fun js(script: String): String {
        var value = ""
        val done = CountDownLatch(1)
        runOnMainSync { view.evaluateJavascript(script) { value = it; done.countDown() } }
        check(done.await(4, TimeUnit.SECONDS))
        return value
    }
    try {
        runOnMainSync {
            dialog = Presentation(targetContext, display.display)
            val density = Density(dialog.context)
            val size = density.queryFontSize(17)
            view = QueryView(dialog.context, Page("area/home.md"), 0, html, size, lightColorScheme())
            report.putFloat("composeDp", with(density) { 17.sp.toDp().value })
            report.putInt("webZoom", view.settings.textZoom)
            check(view.settings.textZoom == 100)
            view.follow = { link = it; navigated.countDown() }
            view.resize = { ready.countDown() }
            dialog.setContentView(FrameLayout(dialog.context).apply { addView(view) })
            dialog.show()
        }
        check(ready.await(8, TimeUnit.SECONDS)) { "No height report. DOM " + js("document.readyState") }
        val advance = js("""
            (() => {
              const span = document.createElement('span');
              span.style.cssText = 'position:absolute;white-space:nowrap;visibility:hidden;max-width:none';
              span.textContent = '正文'.repeat(5);
              document.body.appendChild(span);
              const width = span.getBoundingClientRect().width;
              span.remove();
              return width / 10;
            })()
        """.trimIndent()).toFloat()
        report.putFloat("webGlyphDp", advance)
        check(abs(advance - report.getFloat("composeDp")) < 0.5f) { "Web and Compose font sizes differ" }
        if (table) {
            val visible = "document.querySelectorAll('tbody tr:not([hidden])').length"
            val total = js("document.querySelectorAll('tbody tr').length").toInt()
            val count = js(visible).toInt()
            val initialHeight = view.measured
            report.putInt("entries", total)
            report.putInt("visible", count)
            report.putInt("height", initialHeight)
            check(count in 1 until total)
            val start = js("document.querySelector('tbody tr:not([hidden]) a').href")
            js("document.querySelector('nav button:last-of-type').click()")
            check(js("document.querySelector('tbody tr:not([hidden]) a').href") != start)
            js("document.querySelector('input[type=checkbox]').click()")
            check(js("document.querySelector('input[type=checkbox]').checked") == "true")
            check(js("document.querySelectorAll('tbody tr:not([hidden]):not([data-star=\"1\"])').length") == "0")
            js("document.querySelector('input[type=checkbox]').click()")
            val shrunk = CountDownLatch(1)
            runOnMainSync { view.resize = { if (it < initialHeight) shrunk.countDown() } }
            js("const s=document.querySelector('input[type=search]'); s.value='__NoMatch___'; s.dispatchEvent(new Event('input'))")
            check(js(visible) == "0")
            check(shrunk.await(3, TimeUnit.SECONDS)) { "Height stayed at $initialHeight" }
            val grown = CountDownLatch(1)
            runOnMainSync { view.resize = { if (it >= initialHeight) grown.countDown() } }
            js("s.value=''; s.dispatchEvent(new Event('input'))")
            check(js(visible).toInt() == count)
            check(grown.await(3, TimeUnit.SECONDS)) { "Height failed to recover" }
            val filtered = js("const t=document.querySelector('select'); t.selectedIndex=1; t.dispatchEvent(new Event('change')); " + visible)
            check(filtered.toInt() in 1..count)
        } else {
            check(js("document.querySelector('button').click(); document.querySelector('output').textContent") == "\"2\"")
            check(js("document.querySelector('a').href") == "\"https://sb.invalid/other.md#part\"")
            val density = js("devicePixelRatio").toFloat()
            runOnMainSync {
                val now = SystemClock.uptimeMillis()
                for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                    val touch = MotionEvent.obtain(now, now + action * 50, action, 36 * density, 24 * density, 0)
                    view.dispatchTouchEvent(touch)
                    touch.recycle()
                }
            }
            check(navigated.await(3, TimeUnit.SECONDS) && link == "/other.md#part") { "Unexpected navigation: $link" }
        }
    } finally {
        runOnMainSync {
            dialog.dismiss()
            (view.parent as? FrameLayout)?.removeView(view)
            view.dispose()
        }
        display.release()
        surface.release()
        texture.release()
    }
}
