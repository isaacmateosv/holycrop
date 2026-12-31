package com.holycrop.mobile

import android.app.Application
import android.net.Uri
import android.os.SystemClock
import android.util.Size
import android.view.Surface
import androidx.annotation.StringRes
import androidx.camera.core.CameraSelector
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.viewModelScope
import java.util.concurrent.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job as Coroutine
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

sealed interface Source {
    data object None : Source
    data object Starting : Source
    data object Camera : Source
    data object Clip : Source
    data class Problem(@param:StringRes val title: Int, val needsPermission: Boolean = false) : Source
}

sealed interface Model {
    data object Missing : Model
    data class Downloading(val done: Float) : Model
    data object Loading : Model
    data object Ready : Model
    data class Failed(val reason: String) : Model
}

sealed interface Job {
    data object Idle : Job
    data class Recording(val since: Long) : Job
    data object Saving : Job
    data class Exporting(val done: Float) : Job
}

/** App state: what is on screen, the AI model, recording and export. */
class Studio(app: Application) : AndroidViewModel(app) {
    var source by mutableStateOf<Source>(Source.None)
        private set
    var model by mutableStateOf<Model>(Model.Missing)
        private set
    var job by mutableStateOf<Job>(Job.Idle)
        private set
    var frame by mutableStateOf<LiveFrame?>(null)
        private set
    var aspect by mutableStateOf(Aspect.Tall)
        private set
    var followsTap by mutableStateOf(false)
        private set
    var toast by mutableStateOf<Int?>(null)
        private set
    /** The last video saved, offered for watching until something else starts. */
    var saved by mutableStateOf<Uri?>(null)
        private set
    /** Shows everything the camera sees instead of the finished picture. */
    var showsAll by mutableStateOf(false)
        private set
    private var setupDone by mutableStateOf(false)
    private var chosenZoom by mutableStateOf<Double?>(null)

    private val engine = Engine(app.filesDir.path)
    val pipeline = LivePipeline(engine, ::show)
    val modelMegabytes = engine.modelBytes / 1_000_000.0

    private var cameras: ProcessCameraProvider? = null
    private var front = false
    private var displayDegrees = 0
    private var cameraFacts: CameraFacts? = null
    private var player: ClipPlayer? = null
    private var clip: Uri? = null
    private var recorder: Recorder? = null
    private var toastTimer: Coroutine? = null
    private var missedTaps = 0L

    @Volatile
    private var exportCancelled = false

    private class CameraFacts(val size: Size, val sensorDegrees: Int, val hasTransform: Boolean, val totalDegrees: Int)

    init {
        if (engine.isModelInstalled) {
            setupDone = true
            loadModel()
        }
    }

    /** The welcome screen shows until the AI model works or the person goes on without it. */
    val needsSetup get() = !setupDone

    fun skipSetup() {
        setupDone = true
    }

    fun reopenSetup() {
        setupDone = false
    }

    fun toggleShowsAll() {
        showsAll = !showsAll
    }

    fun noVideoApp() = say(R.string.no_video_app)

    fun dismissSaved() {
        saved = null
    }

    // ---- picture ----

    private fun show(new: LiveFrame) {
        // A late picture of the previous source.
        if (source != Source.Camera && source != Source.Clip) return
        val reshaped = frame?.let { it.width != new.width || it.height != new.height } ?: true
        frame = new
        if (reshaped) applyFraming()
        if (new.snapshot.missedTaps > missedTaps) {
            say(R.string.nobody_there)
            followsTap = false
        }
        missedTaps = new.snapshot.missedTaps
    }

    /** An upright picture already has the shape of the crop: tighten it, or nothing could move. */
    val zoom: Double
        get() = chosenZoom ?: frame?.let {
            val picture = it.width.toDouble() / it.height
            if (picture > aspect.width.toDouble() / aspect.height * 1.2) 1.0 else 1.5
        } ?: 1.0

    fun chooseZoom(zoom: Double) {
        chosenZoom = zoom
        applyFraming()
    }

    fun chooseAspect(new: Aspect) {
        if (job != Job.Idle) return
        aspect = new
        applyFraming()
    }

    private fun applyFraming() = engine.setFraming(aspect, zoom)

    /** A tap on the picture on screen, 0..1 from its top left. */
    fun tap(x: Float, y: Float) {
        val crop = frame?.viewport ?: return
        if (showsAll) tapCanvas(x, y) else tapCanvas(crop.left + x * crop.width(), crop.top + y * crop.height())
    }

    private fun tapCanvas(x: Float, y: Float) {
        if (model != Model.Ready) return say(R.string.model_first)
        engine.tap(x.toDouble(), y.toDouble())
        followsTap = true
    }

    fun followAutomatically() {
        engine.followAutomatically()
        followsTap = false
    }

    // ---- sources ----

    private fun begin(clip: Boolean) {
        source = Source.Starting
        frame = null
        saved = null
        showsAll = false
        followsTap = false
        chosenZoom = null
        pipeline.reset(clip)
    }

    fun startCamera(owner: LifecycleOwner) {
        closeClip()
        begin(clip = false)
        viewModelScope.launch {
            try {
                val provider = cameras ?: ProcessCameraProvider.awaitInstance(getApplication<Application>())
                cameras = provider
                val wanted = if (front) CameraSelector.DEFAULT_FRONT_CAMERA else CameraSelector.DEFAULT_BACK_CAMERA
                val other = if (front) CameraSelector.DEFAULT_BACK_CAMERA else CameraSelector.DEFAULT_FRONT_CAMERA
                val selector = listOf(wanted, other).firstOrNull(provider::hasCamera)
                if (selector == null) {
                    source = Source.Problem(R.string.no_camera)
                    return@launch
                }
                front = selector == CameraSelector.DEFAULT_FRONT_CAMERA
                bind(provider, selector, owner)
                source = Source.Camera
            } catch (e: Exception) {
                android.util.Log.w("HolyCrop", "camera failed", e)
                source = Source.Problem(R.string.camera_failed)
            }
        }
    }

    private fun bind(provider: ProcessCameraProvider, selector: CameraSelector, owner: LifecycleOwner) {
        provider.unbindAll()
        cameraFacts = null
        // A vertical slice of a 1080p picture is only 607 pixels wide, so film in 4K if possible.
        val resolution = ResolutionSelector.Builder()
            .setAspectRatioStrategy(AspectRatioStrategy.RATIO_16_9_FALLBACK_AUTO_STRATEGY)
            .setResolutionStrategy(
                ResolutionStrategy(Size(3840, 2160), ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER_THEN_HIGHER),
            )
            .build()
        val sensorDegrees = provider.getCameraInfo(selector).getSensorRotationDegrees(Surface.ROTATION_0)
        val preview = Preview.Builder().setResolutionSelector(resolution).build()
        preview.setSurfaceProvider(ContextCompat.getMainExecutor(getApplication())) { provide(it, sensorDegrees) }
        provider.bindToLifecycle(owner, selector, preview)
    }

    private fun provide(request: SurfaceRequest, sensorDegrees: Int) {
        val direct = ContextCompat.getMainExecutor(getApplication())
        request.setTransformationInfoListener(direct) { info ->
            cameraFacts = CameraFacts(request.resolution, sensorDegrees, info.hasCameraTransform(), info.rotationDegrees)
            orientCamera()
        }
        val surface = pipeline.open(request.resolution.width, request.resolution.height)
        request.provideSurface(surface, direct) { surface.release() }
    }

    fun displayTurned(rotation: Int) {
        displayDegrees = when (rotation) {
            Surface.ROTATION_90 -> 90
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 270
            else -> 0
        }
        if (cameraFacts != null) orientCamera()
    }

    /**
     * Camera pictures usually arrive with a transform that turns them upright for a phone held
     * upright, mirrored for the front camera. What is left is the way the phone is held.
     */
    private fun orientCamera() {
        if (player != null) return
        val facts = cameraFacts ?: return
        val (w, h) = facts.size.width to facts.size.height
        val orientation = if (facts.hasTransform) {
            val sideways = facts.sensorDegrees % 180 != 0
            Orientation(
                if (sideways) h else w, if (sideways) w else h,
                if (front) displayDegrees else (360 - displayDegrees) % 360, mirrored = front,
            )
        } else {
            Orientation(w, h, facts.totalDegrees)
        }
        pipeline.setOrientation(orientation)
    }

    fun flipCamera(owner: LifecycleOwner) {
        if (job != Job.Idle) return
        front = !front
        startCamera(owner)
    }

    fun cameraRefused() {
        source = Source.Problem(R.string.camera_not_allowed, needsPermission = true)
    }

    fun open(uri: Uri) {
        cameras?.unbindAll()
        closeClip()
        begin(clip = true)
        viewModelScope.launch {
            try {
                player = withContext(Dispatchers.IO) {
                    ClipPlayer(getApplication(), uri, pipeline) { viewModelScope.launch { clipFailed() } }
                }
                clip = uri
                source = Source.Clip
            } catch (e: Exception) {
                android.util.Log.w("HolyCrop", "cannot open the clip", e)
                clipFailed()
            }
        }
    }

    private fun clipFailed() {
        closeClip()
        source = Source.Problem(R.string.clip_failed)
    }

    private fun closeClip() {
        player?.close()
        player = null
        clip = null
    }

    fun enteredBackground() {
        if (job is Job.Recording) stopRecording()
        player?.pause()
    }

    fun becameActive() {
        if (job == Job.Idle) player?.play()
    }

    // ---- model ----

    fun downloadModel() {
        model = Model.Downloading(0f)
        val total = engine.modelBytes.coerceAtLeast(1)
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) {
                    engine.downloadModel { bytes ->
                        viewModelScope.launch {
                            if (model is Model.Downloading) model = Model.Downloading(bytes.toFloat() / total)
                        }
                    }
                }
                loadModel()
            } catch (e: EngineException) {
                model = Model.Failed(e.message.orEmpty())
            }
        }
    }

    /** Loads into the running session, so following starts without restarting the camera. */
    private fun loadModel() {
        model = Model.Loading
        viewModelScope.launch {
            model = try {
                withContext(Dispatchers.IO) { engine.loadModel() }
                setupDone = true
                Model.Ready
            } catch (e: EngineException) {
                Model.Failed(e.message.orEmpty())
            }
        }
    }

    // ---- recording and export ----

    fun startRecording() {
        if (source != Source.Camera || job != Job.Idle) return
        saved = null
        try {
            val new = Recorder(getApplication(), Gallery.newFile(getApplication()), aspect)
            recorder = new
            pipeline.startRecording(new)
            job = Job.Recording(SystemClock.elapsedRealtime())
            if (!new.hasSound) say(R.string.no_sound)
        } catch (e: Exception) {
            android.util.Log.w("HolyCrop", "cannot record", e)
            say(R.string.record_failed)
        }
    }

    fun stopRecording() {
        val done = recorder ?: return
        recorder = null
        job = Job.Saving
        viewModelScope.launch {
            save {
                pipeline.stopRecording()
                done.finish()
            }
            // The phone may have been turned meanwhile.
            orientCamera()
        }
    }

    fun exportClip() {
        val uri = clip ?: return
        if (job != Job.Idle) return
        player?.pause()
        saved = null
        job = Job.Exporting(0f)
        exportCancelled = false
        val aspect = aspect
        viewModelScope.launch {
            var soundLost = false
            save {
                engine.forkForExport().use { fork ->
                    var shown = 0f
                    val result = ClipExporter.export(getApplication(), uri, fork, aspect, { exportCancelled }) { done ->
                        if (done - shown >= 0.01f) {
                            shown = done
                            viewModelScope.launch { if (job is Job.Exporting) job = Job.Exporting(done) }
                        }
                    }
                    soundLost = result.soundLost
                    result.file
                }
            }
            if (soundLost) say(R.string.sound_lost)
            player?.play()
        }
    }

    fun cancelExport() {
        exportCancelled = true
    }

    private suspend fun save(make: () -> java.io.File) {
        try {
            val file = withContext(Dispatchers.Default) { make() }
            job = Job.Saving
            saved = withContext(Dispatchers.IO) { Gallery.save(getApplication(), file) }
        } catch (_: CancellationException) {
            say(R.string.cancelled)
        } catch (e: Exception) {
            android.util.Log.w("HolyCrop", "cannot save: $e", e)
            say(R.string.save_failed)
        }
        job = Job.Idle
    }

    private fun say(@StringRes text: Int) {
        toast = text
        toastTimer?.cancel()
        toastTimer = viewModelScope.launch {
            delay(3_500)
            toast = null
        }
    }

    override fun onCleared() {
        exportCancelled = true
        cameras?.unbindAll()
        recorder?.let {
            pipeline.stopRecording()
            try {
                it.finish()
            } catch (_: java.io.IOException) {
                // Nothing was recorded; there is nobody left to tell.
            }
        }
        closeClip()
        pipeline.close()
        // The engine itself is left to the process: a download or export may still be using it.
    }
}
