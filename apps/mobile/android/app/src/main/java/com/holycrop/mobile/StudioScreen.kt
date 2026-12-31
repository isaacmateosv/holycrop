package com.holycrop.mobile

import android.graphics.SurfaceTexture
import android.net.Uri
import android.os.SystemClock
import android.text.format.DateUtils
import android.view.Surface
import android.view.TextureView
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay

private val Studio950 = Color(0xFF0B0D10)
private val Panel = Color(0xFF151920)
private val Green = Color(0xFF22E584)
private val Red = Color(0xFFFF4D4F)
private val Glass = Color(0xD9151920)

private val Colors = darkColorScheme(
    primary = Green, onPrimary = Color.Black,
    secondaryContainer = Color(0xFF1D4B38), onSecondaryContainer = Green,
    background = Studio950, surface = Studio950, onSurface = Color(0xFFE6E9EF),
    surfaceVariant = Panel, onSurfaceVariant = Color(0xFFC4CAD4), outline = Color(0xFF475061),
)

class Actions(
    val openVideo: () -> Unit,
    val useCamera: () -> Unit,
    val flipCamera: () -> Unit,
    val record: () -> Unit,
    val watch: (Uri) -> Unit,
    val openSettings: () -> Unit,
)

/** One picture, one big button. The picture is the video that gets saved. */
@Composable
fun StudioScreen(studio: Studio, actions: Actions) = MaterialTheme(colorScheme = Colors) {
    CompositionLocalProvider(LocalContentColor provides Colors.onSurface) {
        BoxWithConstraints(Modifier.fillMaxSize().background(Studio950).safeDrawingPadding()) {
            val wide = maxWidth > maxHeight
            if (studio.needsSetup) {
                Welcome(studio, actions)
            } else if (wide) {
                Row(Modifier.fillMaxSize()) {
                    Picture(studio, actions, Modifier.weight(1f).fillMaxHeight())
                    Column(
                        Modifier.width(96.dp).fillMaxHeight().padding(vertical = 12.dp),
                        Arrangement.SpaceEvenly, Alignment.CenterHorizontally,
                    ) { Buttons(studio, actions, wide = true) }
                }
            } else {
                Column(Modifier.fillMaxSize()) {
                    Picture(studio, actions, Modifier.weight(1f).fillMaxWidth())
                    Row(
                        Modifier.height(104.dp).fillMaxWidth().padding(horizontal = 12.dp),
                        Arrangement.SpaceEvenly, Alignment.CenterVertically,
                    ) { Buttons(studio, actions, wide = false) }
                }
            }
            studio.toast?.let { Toast(it, Modifier.align(Alignment.TopCenter)) }
        }
    }
}

// ---- first launch ----

/** Says what the app does and gets the AI model with one button. */
@Composable
private fun Welcome(studio: Studio, actions: Actions) = Box(Modifier.fillMaxSize(), Alignment.Center) {
    Column(
        Modifier.widthIn(max = 340.dp).verticalScroll(rememberScrollState()).padding(24.dp),
        Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally,
    ) {
        Icon(painterResource(R.drawable.ic_person), null, Modifier.size(56.dp), tint = Green)
        Text(
            stringResource(R.string.welcome), style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center,
        )
        when (val model = studio.model) {
            Model.Missing, is Model.Failed -> {
                val failed = model as? Model.Failed
                Text(
                    if (failed == null) stringResource(R.string.welcome_download, studio.modelMegabytes)
                    else stringResource(R.string.model_failed),
                    color = Colors.onSurfaceVariant, textAlign = TextAlign.Center,
                )
                failed?.let {
                    Text(it.reason, style = MaterialTheme.typography.bodySmall, color = Colors.onSurfaceVariant, maxLines = 3)
                }
                val start = {
                    studio.downloadModel()
                    if (studio.source == Source.None) actions.useCamera()
                }
                Button(start, Modifier.fillMaxWidth().height(52.dp)) {
                    Text(stringResource(if (failed == null) R.string.start else R.string.try_again))
                }
                TextButton({
                    studio.skipSetup()
                    if (studio.source == Source.None) actions.useCamera()
                }) { Text(stringResource(R.string.without_following)) }
            }
            is Model.Downloading -> {
                Text(stringResource(R.string.getting_ready), color = Colors.onSurfaceVariant)
                LinearProgressIndicator({ model.done }, Modifier.fillMaxWidth())
            }
            Model.Loading, Model.Ready -> {
                Text(stringResource(R.string.getting_ready), color = Colors.onSurfaceVariant)
                LinearProgressIndicator(Modifier.fillMaxWidth())
            }
        }
    }
}

// ---- picture ----

@Composable
private fun Picture(studio: Studio, actions: Actions, modifier: Modifier) = Box(modifier, Alignment.Center) {
    val source = studio.source
    val frame = studio.frame
    var options by remember { mutableStateOf(false) }
    LaunchedEffect(studio.job is Job.Exporting) { options = false }
    when {
        source is Source.Problem -> ProblemView(source, actions)
        frame == null -> CircularProgressIndicator()
        else -> {
            val ratio =
                if (studio.showsAll) frame.width.toFloat() / frame.height
                else studio.aspect.width.toFloat() / studio.aspect.height
            Fit(ratio) { View(studio, frame, it) }
            // The preview waits while a video is being made, so there is nothing to say about it.
            if (source != Source.Clip || studio.job == Job.Idle) Hints(studio, Modifier.align(Alignment.TopCenter).padding(10.dp))
            Column(
                Modifier.align(Alignment.BottomCenter).padding(10.dp).widthIn(max = 420.dp),
                Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally,
            ) {
                val job = studio.job
                val saved = studio.saved
                if (job is Job.Exporting) {
                    ExportCard(job.done, studio::cancelExport)
                } else if (saved != null) {
                    SavedCard({ actions.watch(saved) }, studio::dismissSaved)
                }
                if (options) Options(studio)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    val label = stringResource(R.string.shape_zoom)
                    Pill({ options = !options }, Modifier.semantics { contentDescription = label }) {
                        Text(studio.aspect.label)
                        Icon(painterResource(if (options) R.drawable.ic_close else R.drawable.ic_expand), null, Modifier.size(18.dp))
                    }
                    Pill(studio::toggleShowsAll) {
                        Text(stringResource(if (studio.showsAll) R.string.show_video else R.string.show_all))
                    }
                }
            }
        }
    }
}

/** The picture. Tap a person to follow them. */
@Composable
private fun View(studio: Studio, frame: LiveFrame, modifier: Modifier) {
    val label = stringResource(R.string.picture_hint)
    val all = studio.showsAll
    Box(
        modifier.clip(RoundedCornerShape(12.dp)).semantics { contentDescription = label }.pointerInput(Unit) {
            detectTapGestures { studio.tap(it.x / size.width, it.y / size.height) }
        },
    ) {
        Screen(
            studio.pipeline, if (all) LivePipeline.Screen.Stage else LivePipeline.Screen.Result, Modifier.fillMaxSize(),
        )
        Canvas(Modifier.fillMaxSize()) { overlay(frame, all) }
    }
}

/** A ring at the feet of everyone who can be followed, green for the person being followed. */
private fun DrawScope.overlay(frame: LiveFrame, all: Boolean) {
    val shown = if (all) WHOLE else frame.viewport
    fun x(v: Float) = (v - shown.left) / shown.width() * size.width
    fun y(v: Float) = (v - shown.top) / shown.height() * size.height

    if (all) {
        val at = Offset(x(frame.viewport.left), y(frame.viewport.top))
        val end = Offset(x(frame.viewport.right), y(frame.viewport.bottom))
        val shade = Color.Black.copy(alpha = 0.5f)
        drawRect(shade, Offset.Zero, Size(size.width, at.y))
        drawRect(shade, Offset(0f, end.y), Size(size.width, (size.height - end.y).coerceAtLeast(0f)))
        drawRect(shade, Offset(0f, at.y), Size(at.x, end.y - at.y))
        drawRect(shade, Offset(end.x, at.y), Size((size.width - end.x).coerceAtLeast(0f), end.y - at.y))
        drawRoundRect(
            Color.White, at, Size(end.x - at.x, end.y - at.y), CornerRadius(4.dp.toPx()), Stroke(2.dp.toPx()),
        )
    }
    for (person in frame.snapshot.people) {
        val width = (x(person.rect.right) - x(person.rect.left)) * 1.2f
        val height = width * 0.28f
        drawOval(
            if (person.isTarget) Green else Color.White.copy(alpha = 0.6f),
            Offset(x(person.rect.centerX()) - width / 2, y(person.rect.bottom) - height / 2), Size(width, height),
            style = Stroke((if (person.isTarget) 3.dp else 1.5.dp).toPx()),
        )
    }
}

/** What is going on, in one short line. */
@Composable
private fun Hints(studio: Studio, modifier: Modifier) = Row(modifier, Arrangement.spacedBy(8.dp)) {
    val snapshot = studio.frame?.snapshot ?: Snapshot()
    val recording = studio.job as? Job.Recording
    if (recording != null) {
        val seconds by produceState(0L, recording) {
            while (true) {
                value = (SystemClock.elapsedRealtime() - recording.since) / 1000
                delay(250)
            }
        }
        Pill {
            Box(Modifier.size(9.dp).background(Red, CircleShape))
            Text(DateUtils.formatElapsedTime(seconds))
        }
    }
    when {
        studio.model == Model.Loading -> Pill { Text(stringResource(R.string.getting_ready)) }
        studio.model != Model.Ready -> Pill(studio::reopenSetup) {
            Text(stringResource(R.string.following_off))
            Text(stringResource(R.string.turn_on), color = Green)
        }
        !snapshot.aiOk -> Pill { Text(stringResource(R.string.status_ai_failed)) }
        studio.followsTap -> {
            val stop = stringResource(R.string.follow_auto)
            Pill(studio::followAutomatically, Modifier.semantics { contentDescription = stop }) {
                Text(
                    stringResource(
                        if (snapshot.status == LockStatus.Locked) R.string.status_choice else R.string.status_searching,
                    ),
                )
                Icon(painterResource(R.drawable.ic_close), null, Modifier.size(18.dp))
            }
        }
        snapshot.status == LockStatus.Idle -> Pill { Text(stringResource(R.string.status_nobody)) }
        // Once filming, the picture says enough.
        recording == null -> Pill { Text(stringResource(R.string.tap_hint)) }
    }
}

@Composable
private fun Pill(onClick: (() -> Unit)? = null, modifier: Modifier = Modifier, content: @Composable () -> Unit) = Row(
    modifier.clip(CircleShape).background(Glass)
        .then(if (onClick != null) Modifier.clickable(role = Role.Button, onClick = onClick) else Modifier)
        .heightIn(min = if (onClick != null) 44.dp else 36.dp).padding(horizontal = 14.dp),
    Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
) { content() }

@Composable
private fun Options(studio: Studio) = Card {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(stringResource(R.string.shape))
        Segments(Aspect.entries, studio.aspect, { it.label }, studio.job == Job.Idle, studio::chooseAspect)
        Text(stringResource(R.string.zoom))
        Segments(
            listOf(1.0, 1.5, 2.0), studio.zoom, { if (it == 1.5) "1.5×" else "${it.toInt()}×" }, true, studio::chooseZoom,
        )
    }
}

@Composable
private fun SavedCard(watch: () -> Unit, dismiss: () -> Unit) = Card {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(
            stringResource(R.string.saved), Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
        )
        Button(watch) { Text(stringResource(R.string.watch)) }
        IconButton(dismiss) { Icon(painterResource(R.drawable.ic_close), stringResource(R.string.close)) }
    }
}

@Composable
private fun ExportCard(done: Float, cancel: () -> Unit) = Card {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
            Text(stringResource(R.string.exporting))
            LinearProgressIndicator({ done }, Modifier.fillMaxWidth())
        }
        OutlinedButton(cancel) { Text(stringResource(R.string.cancel)) }
    }
}

@Composable
private fun Card(content: @Composable () -> Unit) =
    Box(Modifier.fillMaxWidth().background(Glass, RoundedCornerShape(16.dp)).padding(12.dp)) { content() }

/** Gives [content] the largest size of this shape that fits. */
@Composable
private fun Fit(ratio: Float, content: @Composable (Modifier) -> Unit) =
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        content(
            if (maxWidth / maxHeight > ratio) Modifier.size(maxHeight * ratio, maxHeight)
            else Modifier.size(maxWidth, maxWidth / ratio),
        )
    }

/** A view the pipeline draws on. */
@Composable
private fun Screen(pipeline: LivePipeline, screen: LivePipeline.Screen, modifier: Modifier) = key(screen) {
    AndroidView(
        factory = { context ->
            TextureView(context).apply {
                surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                    private var surface: Surface? = null

                    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
                        surface = Surface(texture).also { pipeline.attach(screen, it, width, height) }
                    }

                    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) =
                        pipeline.resize(screen, width, height)

                    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
                        surface?.let {
                            pipeline.detach(screen, it)
                            it.release()
                        }
                        surface = null
                        return true
                    }

                    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit
                }
            }
        },
        modifier = modifier,
    )
}

@Composable
private fun ProblemView(problem: Source.Problem, actions: Actions) = Column(
    Modifier.widthIn(max = 340.dp), Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally,
) {
    Text(stringResource(problem.title), style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)
    Text(
        stringResource(if (problem.needsPermission) R.string.allow_camera else R.string.open_instead),
        color = Colors.onSurfaceVariant, textAlign = TextAlign.Center,
    )
    if (problem.needsPermission) {
        OutlinedButton(actions.openSettings) { Text(stringResource(R.string.open_settings)) }
    }
}

@Composable
private fun <T> Segments(options: List<T>, selected: T, label: (T) -> String, enabled: Boolean, choose: (T) -> Unit) =
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        options.forEachIndexed { index, option ->
            SegmentedButton(
                selected = option == selected, onClick = { choose(option) }, enabled = enabled,
                shape = SegmentedButtonDefaults.itemShape(index, options.size), icon = {},
            ) { Text(label(option)) }
        }
    }

// ---- buttons ----

@Composable
private fun Buttons(studio: Studio, actions: Actions, wide: Boolean) {
    val idle = studio.job == Job.Idle
    Round(R.drawable.ic_video, R.string.open_video, idle, actions.openVideo)
    Box(Modifier.height(72.dp), contentAlignment = Alignment.Center) {
        when {
            studio.job == Job.Saving || studio.job is Job.Exporting -> CircularProgressIndicator()
            studio.source == Source.Clip -> {
                val label = stringResource(R.string.save_video)
                Button(studio::exportClip, Modifier.height(52.dp).semantics { contentDescription = label }) {
                    Icon(painterResource(R.drawable.ic_save), null, Modifier.size(20.dp))
                    if (!wide) Text(stringResource(R.string.save), Modifier.padding(start = 8.dp), maxLines = 1)
                }
            }
            else -> RecordButton(studio.job is Job.Recording, studio.source == Source.Camera, actions.record)
        }
    }
    if (studio.source == Source.Clip) {
        Round(R.drawable.ic_camera, R.string.use_camera, idle, actions.useCamera)
    } else {
        Round(R.drawable.ic_flip, R.string.flip_camera, idle && studio.source == Source.Camera, actions.flipCamera)
    }
}

@Composable
private fun RecordButton(recording: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val label = stringResource(if (recording) R.string.stop else R.string.record)
    Box(
        Modifier.size(72.dp).alpha(if (enabled) 1f else 0.4f).border(4.dp, Color.White, CircleShape).clip(CircleShape)
            .clickable(enabled, role = Role.Button, onClick = onClick).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier.size(if (recording) 30.dp else 58.dp)
                .background(Red, if (recording) RoundedCornerShape(7.dp) else CircleShape),
        )
    }
}

@Composable
private fun Round(@DrawableRes icon: Int, @StringRes label: Int, enabled: Boolean, onClick: () -> Unit) =
    FilledTonalIconButton(onClick, Modifier.size(52.dp), enabled = enabled) {
        Icon(painterResource(icon), stringResource(label))
    }

@Composable
private fun Toast(@StringRes text: Int, modifier: Modifier) = Text(
    stringResource(text),
    modifier.padding(top = 60.dp, start = 24.dp, end = 24.dp).background(Color(0xF02B323D), CircleShape)
        .padding(horizontal = 16.dp, vertical = 10.dp).semantics { liveRegion = LiveRegionMode.Polite },
    textAlign = TextAlign.Center,
)
