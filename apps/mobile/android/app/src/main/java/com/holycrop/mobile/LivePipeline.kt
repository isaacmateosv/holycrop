package com.holycrop.mobile

import android.graphics.RectF
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Log
import android.view.Surface
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

val WHOLE = RectF(0f, 0f, 1f, 1f)

class LiveFrame(val width: Int, val height: Int, val viewport: RectF, val snapshot: Snapshot)

/**
 * Takes pictures from the camera or a playing clip, sends small copies to the AI, and draws the
 * vertical crop of every picture. The AI has its own thread and skips pictures while busy, so it
 * can never hold up the video.
 */
class LivePipeline(private val engine: Engine, private val onFrame: (LiveFrame) -> Unit) {
    enum class Screen { Stage, Result }

    private val thread = HandlerThread("holycrop-gl").apply { start() }
    private val handler = Handler(thread.looper)
    private val main = Handler(Looper.getMainLooper())
    private val analysis = Executors.newSingleThreadExecutor { Thread(it, "holycrop-analysis") }
    private val analysing = AtomicBoolean(false)

    // Used on the GL thread only.
    private lateinit var gl: GlContext
    private lateinit var canvas: Canvas
    private val screens = mutableMapOf<Screen, Pair<Surface, GlContext.Target>>()
    private var orientation: Orientation? = null
    private var recorder: Recorder? = null
    private var encoder: GlContext.Target? = null
    private var inputSurface: Surface? = null

    init {
        handler.post {
            gl = GlContext()
            canvas = Canvas()
            canvas.input.setOnFrameAvailableListener({ draw() }, handler)
        }
    }

    /** Runs [work] on the GL thread and waits for it. */
    private fun <T> sync(work: () -> T): T {
        var result: Result<T>? = null
        val done = CountDownLatch(1)
        handler.post {
            result = runCatching(work)
            done.countDown()
        }
        done.await()
        return checkNotNull(result).getOrThrow()
    }

    /** A fresh surface for a source that delivers buffers of this size. */
    fun open(width: Int, height: Int): Surface = sync {
        orientation = null
        canvas.input.setDefaultBufferSize(width, height)
        Surface(canvas.input).also { inputSurface = it }
    }

    fun setOrientation(new: Orientation?) {
        handler.post { if (recorder == null) orientation = new }
    }

    fun attach(screen: Screen, surface: Surface, width: Int, height: Int) {
        handler.post {
            screens.remove(screen)?.second?.release()
            screens[screen] = surface to gl.Target(surface, width, height)
        }
    }

    fun resize(screen: Screen, width: Int, height: Int) {
        handler.post {
            screens[screen]?.second?.let {
                it.width = width
                it.height = height
            }
        }
    }

    /** Waits until the GL thread has let go of the surface. */
    fun detach(screen: Screen, surface: Surface) = sync {
        if (screens[screen]?.first === surface) screens.remove(screen)?.second?.release()
    }

    /** Forgets the previous source. */
    fun reset(clip: Boolean) {
        handler.post {
            orientation = null
            // After the picture being analysed, so nothing of the old source remains.
            analysis.submit { engine.reset(clip) }.get()
        }
    }

    fun startRecording(new: Recorder) {
        handler.post {
            recorder = new
            encoder = gl.Target(new.surface, new.width, new.height)
        }
    }

    /** After this returns, no more pictures reach the recorder. */
    fun stopRecording() = sync {
        encoder?.release()
        encoder = null
        recorder = null
    }

    private fun draw() {
        val o = orientation
        if (o == null) {
            // Take the picture anyway, or the source stops delivering.
            canvas.input.updateTexImage()
            return
        }
        val time = canvas.update(o)
        val pts = time / 1e9
        val (w, h) = canvas.width to canvas.height
        if (!analysing.get() && engine.wantsFrame(pts)) {
            val (sw, sh) = Engine.analysisSize(w, h)
            val pixels = canvas.readSmall(sw, sh)
            analysing.set(true)
            analysis.execute {
                engine.analyze(pixels, sw, sh, pts)?.let { Log.w("HolyCrop", "analysis: $it") }
                analysing.set(false)
            }
        }
        val viewport = engine.viewport(w, h, pts) ?: return
        recorder?.let { r ->
            encoder?.draw(r.videoTime(time)) { canvas.draw(viewport) }
        }
        screens[Screen.Stage]?.second?.draw { canvas.draw(WHOLE) }
        screens[Screen.Result]?.second?.draw { canvas.draw(viewport) }
        val frame = LiveFrame(w, h, viewport, engine.snapshot())
        main.post { onFrame(frame) }
    }

    fun close() {
        sync {
            screens.values.forEach { it.second.release() }
            screens.clear()
            encoder?.release()
            canvas.release()
            gl.release()
        }
        thread.quitSafely()
        analysis.shutdown()
        analysis.awaitTermination(5, java.util.concurrent.TimeUnit.SECONDS)
    }
}
