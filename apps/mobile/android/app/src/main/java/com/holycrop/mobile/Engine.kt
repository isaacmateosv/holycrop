package com.holycrop.mobile

import android.graphics.RectF
import java.nio.ByteBuffer

/** Crop shapes; the ordinal is the code the engine expects. */
enum class Aspect(val label: String, val width: Int, val height: Int) {
    Tall("9:16", 1080, 1920),
    Portrait("4:5", 1080, 1350),
    Square("1:1", 1080, 1080),
}

enum class LockStatus { Idle, Locked, Searching, Fallback }

class Person(val rect: RectF, val isTarget: Boolean)

class Snapshot(
    val status: LockStatus = LockStatus.Idle,
    val people: List<Person> = emptyList(),
    val missedTaps: Long = 0,
    val aiOk: Boolean = true,
)

class EngineException(message: String) : Exception(message)

/**
 * Kotlin face of the Rust engine (crates/holycrop-mobile). The engine does its own locking, and
 * [viewport] never waits for the AI. Call [close] once, after every thread using it has stopped.
 */
class Engine private constructor(private var handle: Long) : AutoCloseable {
    constructor(dataFolder: String) : this(nativeNew(dataFolder)) {
        if (handle == 0L) throw EngineException("cannot open $dataFolder")
    }

    fun interface Progress {
        fun onProgress(bytes: Long)
    }

    /** A separate session for exporting the open clip: same model, framing and taps. */
    fun forkForExport() = Engine(nativeFork(handle))

    override fun close() {
        nativeFree(handle)
        handle = 0
    }

    val isModelInstalled get() = nativeModelInstalled(handle)
    val modelBytes get() = nativeModelBytes(handle)

    /** Blocks until the model is downloaded and verified. */
    fun downloadModel(progress: Progress) {
        nativeModelDownload(handle, progress)?.let { throw EngineException(it) }
    }

    /** Blocks while the model loads into the running session. */
    fun loadModel() {
        nativeModelLoad(handle)?.let { throw EngineException(it) }
    }

    fun wantsFrame(pts: Double) = nativeWantsFrame(handle, pts)

    /** Runs the AI on tightly packed RGBA pixels, top row first. */
    fun analyze(rgba: ByteBuffer, width: Int, height: Int, pts: Double): String? =
        nativeAnalyze(handle, rgba, width, height, pts)

    /** The crop at [pts] in 0..1 coordinates from the top left. */
    fun viewport(width: Int, height: Int, pts: Double): RectF? =
        nativeViewport(handle, width, height, pts)?.let { rect(it, 0) }

    fun snapshot(): Snapshot {
        val v = nativeSnapshot(handle) ?: return Snapshot()
        return Snapshot(
            status = LockStatus.entries.getOrElse(v[0].toInt()) { LockStatus.Idle },
            missedTaps = v[2].toLong(),
            aiOk = v[3] != 0.0,
            people = (4 until v.size step 6).map { Person(rect(v, it + 1), v[it + 5] != 0.0) },
        )
    }

    fun tap(x: Double, y: Double) = nativeTap(handle, x, y)
    fun followAutomatically() = nativeFollowAuto(handle)
    fun setFraming(aspect: Aspect, zoom: Double) = nativeSetFraming(handle, aspect.ordinal, zoom)
    fun reset(clip: Boolean) = nativeReset(handle, clip)

    companion object {
        init {
            System.loadLibrary("holycrop_mobile")
        }

        fun analysisSize(width: Int, height: Int): IntArray = nativeAnalysisSize(width, height)

        private fun rect(v: DoubleArray, i: Int) = RectF(
            v[i].toFloat(), v[i + 1].toFloat(), (v[i] + v[i + 2]).toFloat(), (v[i + 1] + v[i + 3]).toFloat(),
        )

        @JvmStatic private external fun nativeNew(dataFolder: String): Long
        @JvmStatic private external fun nativeFork(handle: Long): Long
        @JvmStatic private external fun nativeFree(handle: Long)
        @JvmStatic private external fun nativeModelInstalled(handle: Long): Boolean
        @JvmStatic private external fun nativeModelBytes(handle: Long): Long
        @JvmStatic private external fun nativeModelDownload(handle: Long, progress: Progress): String?
        @JvmStatic private external fun nativeModelLoad(handle: Long): String?
        @JvmStatic private external fun nativeAnalysisSize(width: Int, height: Int): IntArray
        @JvmStatic private external fun nativeWantsFrame(handle: Long, pts: Double): Boolean
        @JvmStatic private external fun nativeAnalyze(
            handle: Long, rgba: ByteBuffer, width: Int, height: Int, pts: Double,
        ): String?
        @JvmStatic private external fun nativeViewport(
            handle: Long, width: Int, height: Int, pts: Double,
        ): DoubleArray?
        @JvmStatic private external fun nativeSnapshot(handle: Long): DoubleArray?
        @JvmStatic private external fun nativeTap(handle: Long, x: Double, y: Double)
        @JvmStatic private external fun nativeFollowAuto(handle: Long)
        @JvmStatic private external fun nativeSetFraming(handle: Long, aspect: Int, zoom: Double)
        @JvmStatic private external fun nativeReset(handle: Long, clip: Boolean)
    }
}
