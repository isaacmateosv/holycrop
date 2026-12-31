package com.holycrop.mobile

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.display.DisplayManager
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.core.content.ContextCompat

class MainActivity : ComponentActivity() {
    private val studio: Studio by viewModels()

    private val askCamera = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        if (allowed) studio.startCamera(this) else studio.cameraRefused()
    }
    private val askMicrophone = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        // Without the microphone the video is recorded without sound.
        studio.startRecording()
    }
    private val pickVideo = registerForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        uri?.let(studio::open)
    }

    // Turning the phone upside down does not change the configuration, only the display.
    private val displays = object : DisplayManager.DisplayListener {
        override fun onDisplayChanged(id: Int) = reportRotation()
        override fun onDisplayAdded(id: Int) = Unit
        override fun onDisplayRemoved(id: Int) = Unit
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge(SystemBarStyle.dark(0), SystemBarStyle.dark(0))
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        getSystemService(DisplayManager::class.java).registerDisplayListener(displays, null)
        reportRotation()
        setContent {
            StudioScreen(
                studio,
                Actions(
                    openVideo = {
                        pickVideo.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.VideoOnly))
                    },
                    useCamera = ::useCamera,
                    flipCamera = { studio.flipCamera(this) },
                    record = ::record,
                    watch = ::watch,
                    openSettings = {
                        startActivity(
                            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)),
                        )
                    },
                ),
            )
        }
        // Also after the system rebuilt this screen: the camera belongs to the new one.
        if (!studio.needsSetup && (studio.source == Source.None || studio.source == Source.Camera)) useCamera()
    }

    override fun onStart() {
        super.onStart()
        val source = studio.source
        // Back from Settings with the camera allowed.
        if (source is Source.Problem && source.needsPermission && has(Manifest.permission.CAMERA)) useCamera()
        studio.becameActive()
    }

    override fun onStop() {
        studio.enteredBackground()
        super.onStop()
    }

    override fun onDestroy() {
        getSystemService(DisplayManager::class.java).unregisterDisplayListener(displays)
        super.onDestroy()
    }

    private fun has(permission: String) =
        ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED

    private fun useCamera() {
        if (has(Manifest.permission.CAMERA)) studio.startCamera(this) else askCamera.launch(Manifest.permission.CAMERA)
    }

    private fun record() {
        when {
            studio.job is Job.Recording -> studio.stopRecording()
            has(Manifest.permission.RECORD_AUDIO) -> studio.startRecording()
            else -> askMicrophone.launch(Manifest.permission.RECORD_AUDIO)
        }
    }

    private fun watch(video: Uri) {
        val view = Intent(Intent.ACTION_VIEW).setDataAndType(video, "video/mp4")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        try {
            startActivity(view)
        } catch (_: ActivityNotFoundException) {
            studio.noVideoApp()
        }
    }

    private fun reportRotation() {
        ContextCompat.getDisplayOrDefault(this).let { studio.displayTurned(it.rotation) }
    }
}
