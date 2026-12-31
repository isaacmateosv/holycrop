package com.holycrop.mobile

import android.Manifest
import android.annotation.SuppressLint
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaMuxer
import android.media.MediaRecorder
import android.net.Uri
import android.os.SystemClock
import android.provider.MediaStore
import android.view.Surface
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.concurrent.thread
import kotlin.math.abs

/** Collects encoded video and sound; the file starts once every expected track is known. */
class Mp4Writer(file: File, private val tracks: Int) {
    private class Sample(val track: Int, val data: ByteBuffer, val info: MediaCodec.BufferInfo)

    private val muxer = MediaMuxer(file.path, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
    private val waiting = mutableListOf<Sample>()
    private var known = 0
    private var started = false

    @Synchronized
    fun addTrack(format: MediaFormat): Int {
        val track = muxer.addTrack(format)
        if (++known == tracks) {
            muxer.start()
            started = true
            waiting.forEach { muxer.writeSampleData(it.track, it.data, it.info) }
            waiting.clear()
        }
        return track
    }

    @Synchronized
    fun write(track: Int, data: ByteBuffer, info: MediaCodec.BufferInfo) {
        if (started) {
            muxer.writeSampleData(track, data, info)
            return
        }
        val copy = ByteBuffer.allocate(info.size)
        data.position(info.offset).limit(info.offset + info.size)
        copy.put(data).flip()
        waiting += Sample(
            track, copy, MediaCodec.BufferInfo().apply { set(0, info.size, info.presentationTimeUs, info.flags) },
        )
    }

    /** False when nothing was written. */
    @Synchronized
    fun close(): Boolean {
        val complete = started && runCatching { muxer.stop() }.isSuccess
        muxer.release()
        return complete
    }
}

/** The phone's H.264 encoder, fed through [surface]. */
class VideoEncoder(width: Int, height: Int, frameRate: Int, private val writer: Mp4Writer) {
    private val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
    val surface: Surface
    private val drain: Thread

    @Volatile
    var error: Throwable? = null
        private set

    init {
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, 12_000_000)
            setInteger(MediaFormat.KEY_FRAME_RATE, frameRate)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
        }
        codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        surface = codec.createInputSurface()
        codec.start()
        drain = thread(name = "holycrop-video-encoder") {
            try {
                drainCodec(codec, writer)
            } catch (e: Exception) {
                error = e
            }
        }
    }

    fun finish() {
        try {
            codec.signalEndOfInputStream()
        } catch (e: IllegalStateException) {
            error = error ?: e
            codec.stopQuietly()
        }
        drain.join()
        release()
    }

    private fun release() {
        codec.stopQuietly()
        codec.release()
        surface.release()
    }
}

/** Stops a codec that may already have failed. */
fun MediaCodec.stopQuietly() = try {
    stop()
} catch (_: IllegalStateException) {
    // It has stopped by itself.
}

/** Moves encoded data to the file until the stream ends. */
private fun drainCodec(codec: MediaCodec, writer: Mp4Writer) {
    val info = MediaCodec.BufferInfo()
    var track = -1
    while (true) {
        val index = codec.dequeueOutputBuffer(info, 10_000)
        if (index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
            track = writer.addTrack(codec.outputFormat)
        } else if (index >= 0) {
            val data = codec.getOutputBuffer(index)
            val isConfig = info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0
            if (data != null && info.size > 0 && !isConfig && track >= 0) writer.write(track, data, info)
            codec.releaseOutputBuffer(index, false)
            if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) return
        }
    }
}

/** Records the vertical video with sound from the microphone. */
class Recorder(context: Context, val file: File, aspect: Aspect) {
    val width = aspect.width
    val height = aspect.height
    val hasSound: Boolean

    private val writer: Mp4Writer
    private val video: VideoEncoder
    private var microphone: Microphone? = null
    private val startNs = System.nanoTime()
    private var clockShift: Long? = null
    private var lastVideo = -1L

    val surface get() = video.surface

    init {
        hasSound = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        val source = if (hasSound) openMicrophone() else null
        writer = Mp4Writer(file, if (source != null) 2 else 1)
        video = VideoEncoder(width, height, 30, writer)
        microphone = source?.let { Microphone(it, writer, startNs) }
    }

    /** Time of a camera picture in the recording. Cameras count from one of two system clocks. */
    fun videoTime(cameraNs: Long): Long {
        val shift = clockShift ?: run {
            val uptime = System.nanoTime()
            val sinceBoot = SystemClock.elapsedRealtimeNanos()
            (if (abs(uptime - cameraNs) <= abs(sinceBoot - cameraNs)) 0 else sinceBoot - uptime)
                .also { clockShift = it }
        }
        lastVideo = maxOf(cameraNs - shift - startNs, lastVideo + 1_000)
        return lastVideo.coerceAtLeast(0)
    }

    /** Completes the file. Call after the last picture was drawn. */
    fun finish(): File {
        microphone?.finish()
        video.finish()
        if (!writer.close() || video.error != null) {
            file.delete()
            throw IOException("recording failed", video.error)
        }
        return file
    }

    @SuppressLint("MissingPermission") // Checked in init.
    private fun openMicrophone(): AudioRecord? {
        val minimum = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        if (minimum <= 0) return null
        val record = AudioRecord(
            MediaRecorder.AudioSource.CAMCORDER, RATE, AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT, maxOf(minimum, RATE / 2),
        )
        if (record.state == AudioRecord.STATE_INITIALIZED) return record
        record.release()
        return null
    }

    companion object {
        const val RATE = 48_000
    }
}

/** More than the microphone buffer holds (half a second), so a late read alone never triggers it. */
private const val MAX_SOUND_LAG_US = 700_000L

private class Microphone(private val record: AudioRecord, writer: Mp4Writer, startNs: Long) {
    @Volatile
    private var running = true
    private val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC)
    private val feed: Thread
    private val drain: Thread

    init {
        val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, Recorder.RATE, 1).apply {
            setInteger(MediaFormat.KEY_BIT_RATE, 128_000)
            setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
        }
        codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        codec.start()
        record.startRecording()
        drain = thread(name = "holycrop-audio-encoder") {
            try {
                drainCodec(codec, writer)
            } catch (e: Exception) {
                android.util.Log.w("HolyCrop", "sound encoder failed", e)
            }
        }
        feed = thread(name = "holycrop-microphone") {
            var samples = 0L
            var firstUs = -1L
            while (true) {
                val index = codec.dequeueInputBuffer(20_000)
                if (index < 0) continue
                val buffer = codec.getInputBuffer(index) ?: continue
                // The end is sent even when the microphone fails, so the file can complete.
                val bytes = if (running) record.read(buffer, minOf(buffer.capacity(), 4096)) else -1
                val lengthNs = maxOf(bytes, 0) / 2 * 1_000_000_000L / Recorder.RATE
                val clockUs = ((System.nanoTime() - lengthNs - startNs) / 1000).coerceAtLeast(0)
                var time = firstUs + samples * 1_000_000 / Recorder.RATE
                // Counting samples keeps the sound smooth. Start again from the clock when a busy
                // phone has lost some, or the sound would run ahead of the picture.
                if (firstUs < 0 || clockUs - time > MAX_SOUND_LAG_US) {
                    firstUs = clockUs
                    samples = 0
                    time = clockUs
                }
                if (bytes < 0) {
                    codec.queueInputBuffer(index, 0, 0, time, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                    break
                }
                samples += bytes / 2
                codec.queueInputBuffer(index, 0, bytes, time, 0)
            }
        }
    }

    fun finish() {
        running = false
        feed.join()
        drain.join()
        if (record.recordingState == AudioRecord.RECORDSTATE_RECORDING) record.stop()
        record.release()
        codec.stopQuietly()
        codec.release()
    }
}

object Gallery {
    fun newFile(context: Context) = File(context.cacheDir, "HolyCrop-${System.nanoTime()}.mp4")

    /** Moves a finished video to Movies/Holy Crop, where the gallery shows it. */
    fun save(context: Context, file: File): Uri {
        val name = "HolyCrop ${SimpleDateFormat("yyyy-MM-dd HH.mm.ss", Locale.US).format(Date())}.mp4"
        val values = ContentValues().apply {
            put(MediaStore.Video.Media.DISPLAY_NAME, name)
            put(MediaStore.Video.Media.MIME_TYPE, "video/mp4")
            put(MediaStore.Video.Media.RELATIVE_PATH, "Movies/Holy Crop")
            put(MediaStore.Video.Media.IS_PENDING, 1)
        }
        val resolver = context.contentResolver
        val uri = resolver.insert(MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), values)
            ?: throw IOException("the gallery refused the video")
        try {
            val target = resolver.openOutputStream(uri) ?: throw IOException("the gallery refused the video")
            target.use { out -> file.inputStream().use { it.copyTo(out) } }
            resolver.update(uri, ContentValues().apply { put(MediaStore.Video.Media.IS_PENDING, 0) }, null, null)
        } catch (e: IOException) {
            resolver.delete(uri, null, null)
            throw e
        }
        file.delete()
        return uri
    }
}
