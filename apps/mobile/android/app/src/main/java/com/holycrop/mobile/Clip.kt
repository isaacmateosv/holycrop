package com.holycrop.mobile

import android.content.Context
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.view.Surface
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.CancellationException
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Decodes the video of a clip onto a surface. Use it from one thread. */
private class ClipDecoder(context: Context, uri: Uri) : AutoCloseable {
    private val extractor = MediaExtractor()
    private val format: MediaFormat
    private var codec: MediaCodec? = null
    private val info = MediaCodec.BufferInfo()
    private var inputDone = false

    val orientation: Orientation
    val durationUs: Long

    init {
        extractor.setDataSource(context, uri, null)
        val track = extractor.findTrack("video/")
        if (track < 0) {
            extractor.release()
            throw IOException("no video in this file")
        }
        extractor.selectTrack(track)
        format = extractor.getTrackFormat(track)
        val rotation = format.int(MediaFormat.KEY_ROTATION, 0)
        orientation = Orientation(
            format.getInteger(MediaFormat.KEY_WIDTH), format.getInteger(MediaFormat.KEY_HEIGHT), rotation,
        )
        durationUs = if (format.containsKey(MediaFormat.KEY_DURATION)) format.getLong(MediaFormat.KEY_DURATION) else 0
        // The canvas turns the picture; the decoder must not do it as well.
        format.setInteger(MediaFormat.KEY_ROTATION, 0)
        if (Build.VERSION.SDK_INT >= 31) {
            format.setInteger(MediaFormat.KEY_COLOR_TRANSFER_REQUEST, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)
        }
    }

    val frameRate get() = format.int(MediaFormat.KEY_FRAME_RATE, 30).coerceIn(1, 120)

    fun start(surface: Surface) {
        codec = MediaCodec.createDecoderByType(checkNotNull(format.getString(MediaFormat.KEY_MIME))).apply {
            configure(this@ClipDecoder.format, surface, null, 0)
            start()
        }
    }

    /**
     * Decodes the next picture, lets [present] wait for its time, and shows it. Returns false at
     * the end of the clip.
     */
    fun next(present: (timeUs: Long) -> Unit): Boolean {
        val codec = checkNotNull(codec)
        while (true) {
            if (!inputDone) {
                val index = codec.dequeueInputBuffer(0)
                if (index >= 0) {
                    val size = extractor.readSampleData(checkNotNull(codec.getInputBuffer(index)), 0)
                    if (size < 0) {
                        codec.queueInputBuffer(index, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                        inputDone = true
                    } else {
                        codec.queueInputBuffer(index, 0, size, extractor.sampleTime, 0)
                        extractor.advance()
                    }
                }
            }
            val index = codec.dequeueOutputBuffer(info, 5_000)
            if (index < 0) continue
            if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) {
                codec.releaseOutputBuffer(index, false)
                return false
            }
            present(info.presentationTimeUs)
            codec.releaseOutputBuffer(index, info.presentationTimeUs * 1000)
            return true
        }
    }

    fun rewind() {
        extractor.seekTo(0, MediaExtractor.SEEK_TO_CLOSEST_SYNC)
        codec?.flush()
        inputDone = false
    }

    override fun close() {
        codec?.stopQuietly()
        codec?.release()
        extractor.release()
    }
}

private fun MediaFormat.int(key: String, default: Int) =
    if (containsKey(key)) runCatching { getInteger(key) }.getOrElse { getFloat(key).toInt() } else default

private fun MediaExtractor.findTrack(prefix: String) = (0 until trackCount).firstOrNull {
    getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith(prefix) == true
} ?: -1

/** Plays a clip into the live pipeline in a loop, without sound. */
class ClipPlayer(context: Context, uri: Uri, pipeline: LivePipeline, onError: () -> Unit) {
    @Volatile
    private var running = true

    @Volatile
    private var paused = false
    private val worker: Thread

    init {
        val decoder = ClipDecoder(context, uri)
        val o = decoder.orientation
        val surface = pipeline.open(o.width, o.height)
        pipeline.setOrientation(o)
        worker = thread(name = "holycrop-player") {
            try {
                decoder.start(surface)
                play(decoder)
            } catch (e: Exception) {
                android.util.Log.w("HolyCrop", "playback failed", e)
                if (running) onError()
            } finally {
                decoder.close()
                surface.release()
            }
        }
    }

    private fun play(decoder: ClipDecoder) {
        var startNs = -1L
        while (running) {
            if (paused) {
                Thread.sleep(30)
                startNs = -1
                continue
            }
            val more = decoder.next { timeUs ->
                val now = System.nanoTime()
                if (startNs < 0) startNs = now - timeUs * 1000
                val wait = startNs + timeUs * 1000 - now
                if (wait > 0) Thread.sleep(minOf(wait / 1_000_000, 500))
            }
            if (!more) {
                decoder.rewind()
                startNs = -1
            }
        }
    }

    fun pause() {
        paused = true
    }

    fun play() {
        paused = false
    }

    fun close() {
        running = false
        worker.join()
    }
}

/** Makes the vertical version of a clip, as fast as the phone can. Blocks. */
object ClipExporter {
    class Result(val file: File, val soundLost: Boolean)

    private const val MAX_PICTURE_WAIT_S = 30

    private val fileSound = setOf(MediaFormat.MIMETYPE_AUDIO_AAC, MediaFormat.MIMETYPE_AUDIO_AMR_NB, MediaFormat.MIMETYPE_AUDIO_AMR_WB)

    fun export(
        context: Context, uri: Uri, engine: Engine, aspect: Aspect,
        cancelled: () -> Boolean, progress: (Float) -> Unit,
    ): Result {
        val file = Gallery.newFile(context)
        val sound = MediaExtractor().apply { setDataSource(context, uri, null) }
        val soundTrack = sound.findTrack("audio/")
        val canCopy = soundTrack >= 0 &&
            sound.getTrackFormat(soundTrack).getString(MediaFormat.KEY_MIME) in fileSound
        val writer = Mp4Writer(file, if (canCopy) 2 else 1)
        var complete = false
        try {
            exportVideo(context, uri, engine, aspect, writer, cancelled, progress) {
                if (canCopy) copySound(sound, soundTrack, writer, cancelled)
            }
            complete = true
        } finally {
            sound.release()
            val written = writer.close()
            if (!complete || !written) file.delete()
            if (complete && !written) throw IOException("nothing was written")
        }
        return Result(file, soundLost = soundTrack >= 0 && !canCopy)
    }

    private fun exportVideo(
        context: Context, uri: Uri, engine: Engine, aspect: Aspect, writer: Mp4Writer,
        cancelled: () -> Boolean, progress: (Float) -> Unit, sound: () -> Unit,
    ) {
        val arrivals = HandlerThread("holycrop-export-frames").apply { start() }
        val arrived = Semaphore(0)
        var encoder: VideoEncoder? = null
        val gl = GlContext()
        try {
            ClipDecoder(context, uri).use { decoder ->
                val canvas = Canvas()
                canvas.input.setOnFrameAvailableListener({ arrived.release() }, Handler(arrivals.looper))
                val surface = Surface(canvas.input)
                encoder = VideoEncoder(aspect.width, aspect.height, decoder.frameRate, writer)
                val target = gl.Target(encoder.surface, aspect.width, aspect.height)
                decoder.start(surface)
                sound()
                var timeUs = 0L
                while (decoder.next { timeUs = it }) {
                    if (cancelled()) throw CancellationException()
                    encoder.error?.let { throw IOException("the encoder failed", it) }
                    // One picture at a time, so none is skipped.
                    // A busy phone can take many seconds to deliver the first one.
                    var waited = 0
                    while (!arrived.tryAcquire(1, TimeUnit.SECONDS)) {
                        if (cancelled()) throw CancellationException()
                        if (++waited == MAX_PICTURE_WAIT_S) throw IOException("the decoder stopped")
                    }
                    canvas.update(decoder.orientation)
                    val pts = timeUs / 1e6
                    val (w, h) = canvas.width to canvas.height
                    if (engine.wantsFrame(pts)) {
                        val (sw, sh) = Engine.analysisSize(w, h)
                        engine.analyze(canvas.readSmall(sw, sh), sw, sh, pts)
                    }
                    val viewport = engine.viewport(w, h, pts) ?: throw IOException("no crop for this video")
                    if (!target.draw(timeUs * 1000) { canvas.draw(viewport) }) throw IOException("the encoder stopped")
                    if (decoder.durationUs > 0) progress((timeUs.toFloat() / decoder.durationUs).coerceIn(0f, 1f))
                }
                target.release()
                surface.release()
                canvas.release()
            }
        } finally {
            encoder?.finish()
            gl.release()
            arrivals.quitSafely()
        }
        encoder?.error?.let { throw IOException("the encoder failed", it) }
    }

    private fun copySound(extractor: MediaExtractor, source: Int, writer: Mp4Writer, cancelled: () -> Boolean) {
        extractor.selectTrack(source)
        val format = extractor.getTrackFormat(source)
        val track = writer.addTrack(format)
        val buffer = ByteBuffer.allocateDirect(format.int(MediaFormat.KEY_MAX_INPUT_SIZE, 256 * 1024).coerceAtLeast(64 * 1024))
        val info = MediaCodec.BufferInfo()
        while (!cancelled()) {
            val size = extractor.readSampleData(buffer, 0)
            if (size < 0) return
            info.set(0, size, extractor.sampleTime, MediaCodec.BUFFER_FLAG_KEY_FRAME)
            if (extractor.sampleTime >= 0) writer.write(track, buffer, info)
            buffer.clear()
            extractor.advance()
        }
    }
}
