package com.holycrop.mobile

import android.graphics.RectF
import android.graphics.SurfaceTexture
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
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.produceState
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay

private val Studio950 = Color(0xFF0B0D10)
private val Panel = Color(0xFF151920)
private val Green = Color(0xFF22E584)
private val Red = Color(0xFFFF4D4F)
private val Amber = Color(0xFFFFB020)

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
    val openSettings: () -> Unit,
)

@Composable
fun StudioScreen(studio: Studio, actions: Actions) = MaterialTheme(colorScheme = Colors) {
    androidx.compose.runtime.CompositionLocalProvider(
        androidx.compose.material3.LocalContentColor provides Colors.onSurface,
    ) {
        Box(Modifier.fillMaxSize().background(Studio950)) {
            BoxWithConstraints(Modifier.fillMaxSize().safeDrawingPadding()) {
                val wide = maxWidth > maxHeight
                if (wide) {
                    Row(Modifier.fillMaxSize()) {
                        Content(studio, actions, wide = true, Modifier.weight(1f).fillMaxHeight())
                        Controls(studio, actions, wide = true, Modifier.width(250.dp).fillMaxHeight())
                    }
                } else {
                    Column(Modifier.fillMaxSize()) {
                        Content(studio, actions, wide = false, Modifier.weight(1f).fillMaxWidth())
                        Controls(studio, actions, wide = false, Modifier.fillMaxWidth())
                    }
                }
                studio.toast?.let { Toast(it, Modifier.align(Alignment.TopCenter)) }
            }
        }
    }
}

@Composable
private fun Content(studio: Studio, actions: Actions, wide: Boolean, modifier: Modifier) =
    Column(modifier.padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        StatusBar(studio)
        Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
            val source = studio.source
            val frame = studio.frame
            when {
                source is Source.Problem -> ProblemView(source, actions)
                frame == null -> CircularProgressIndicator()
                else -> Pictures(studio, frame, wide)
            }
        }
        ModelCard(studio)
        Spacer(Modifier.height(4.dp))
    }

// ---- pictures ----

/** The whole picture with the moving frame, and the vertical result. */
@Composable
private fun Pictures(studio: Studio, frame: LiveFrame, wide: Boolean) {
    val result = @Composable { modifier: Modifier ->
        val shape = RoundedCornerShape(10.dp)
        val label = stringResource(R.string.vertical_video)
        Screen(
            studio.pipeline, LivePipeline.Screen.Result,
            modifier.clip(shape).border(2.dp, Green, shape).semantics { contentDescription = label },
        )
    }
    val aspect = studio.aspect.width.toFloat() / studio.aspect.height
    if (frame.height > frame.width && !wide) {
        Fit(frame.width.toFloat() / frame.height) { Stage(studio, frame, it) }
        Box(Modifier.fillMaxSize().padding(10.dp), contentAlignment = Alignment.BottomEnd) {
            result(Modifier.height(200.dp).aspectRatio(aspect, matchHeightConstraintsFirst = true))
        }
    } else if (wide) {
        Row(
            Modifier.fillMaxSize(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f).fillMaxHeight(), Alignment.Center) {
                Fit(frame.width.toFloat() / frame.height) { Stage(studio, frame, it) }
            }
            result(Modifier.fillMaxHeight().aspectRatio(aspect, matchHeightConstraintsFirst = true))
        }
    } else {
        Column(
            Modifier.fillMaxSize(), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally,
        ) {
            Stage(studio, frame, Modifier.fillMaxWidth().aspectRatio(frame.width.toFloat() / frame.height))
            Box(Modifier.weight(1f).fillMaxWidth(), Alignment.Center) { Fit(aspect) { result(it) } }
        }
    }
}

/** Gives [content] the largest size of this shape that fits. */
@Composable
private fun Fit(ratio: Float, content: @Composable (Modifier) -> Unit) =
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        content(
            if (maxWidth / maxHeight > ratio) Modifier.size(maxHeight * ratio, maxHeight)
            else Modifier.size(maxWidth, maxWidth / ratio),
        )
    }

/** The source picture. Tap a person to follow them. */
@Composable
private fun Stage(studio: Studio, frame: LiveFrame, modifier: Modifier) {
    val label = stringResource(R.string.stage_hint)
    Box(
        modifier.clip(RoundedCornerShape(8.dp)).semantics { contentDescription = label }.pointerInput(Unit) {
            detectTapGestures { studio.tap(it.x / size.width, it.y / size.height) }
        },
    ) {
        Screen(studio.pipeline, LivePipeline.Screen.Stage, Modifier.fillMaxSize())
        Canvas(Modifier.fillMaxSize()) { overlay(frame) }
    }
}

private fun DrawScope.overlay(frame: LiveFrame) {
    fun place(r: RectF) = Offset(r.left * size.width, r.top * size.height) to
        Size(r.width() * size.width, r.height() * size.height)

    val (at, crop) = place(frame.viewport)
    val shade = Color.Black.copy(alpha = 0.5f)
    drawRect(shade, Offset.Zero, Size(size.width, at.y))
    drawRect(shade, Offset(0f, at.y + crop.height), Size(size.width, (size.height - at.y - crop.height).coerceAtLeast(0f)))
    drawRect(shade, Offset(0f, at.y), Size(at.x, crop.height))
    drawRect(shade, Offset(at.x + crop.width, at.y), Size((size.width - at.x - crop.width).coerceAtLeast(0f), crop.height))
    for (person in frame.snapshot.people) {
        val (corner, box) = place(person.rect)
        drawRoundRect(
            if (person.isTarget) Green else Color.White.copy(alpha = 0.75f), corner, box, CornerRadius(5.dp.toPx()),
            Stroke((if (person.isTarget) 2.5.dp else 1.5.dp).toPx()),
        )
    }
    drawRoundRect(Green, at, crop, CornerRadius(4.dp.toPx()), Stroke(2.dp.toPx()))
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

// ---- status and model ----

@Composable
private fun StatusBar(studio: Studio) = Row(
    Modifier.fillMaxWidth().heightIn(min = 32.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
) {
    val snapshot = studio.frame?.snapshot ?: Snapshot()
    val (color, text) = when {
        studio.model != Model.Ready -> Color.Gray to R.string.status_no_model
        !snapshot.aiOk -> Red to R.string.status_ai_failed
        snapshot.status == LockStatus.Locked ->
            Green to if (studio.followsTap) R.string.status_choice else R.string.status_auto
        snapshot.status == LockStatus.Idle -> Color.Gray to R.string.status_nobody
        else -> Amber to R.string.status_searching
    }
    Box(Modifier.size(9.dp).background(color, CircleShape))
    Text(stringResource(text), Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
    (studio.job as? Job.Recording)?.let { recording ->
        val seconds by produceState(0L, recording) {
            while (true) {
                value = (SystemClock.elapsedRealtime() - recording.since) / 1000
                delay(250)
            }
        }
        Box(Modifier.size(9.dp).background(Red, CircleShape))
        Text(DateUtils.formatElapsedTime(seconds))
    }
}

/** Offers the AI model in one tap, from the first launch until it is loaded. */
@Composable
private fun ModelCard(studio: Studio) {
    val model = studio.model
    if (model == Model.Ready) return
    Column(
        Modifier.widthIn(max = 460.dp).fillMaxWidth().background(Panel, RoundedCornerShape(12.dp)).padding(12.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        when (model) {
            Model.Missing -> {
                Text(stringResource(R.string.model_needed))
                Button(studio::downloadModel, Modifier.fillMaxWidth()) {
                    Text(stringResource(R.string.model_get, studio.modelMegabytes))
                }
            }
            is Model.Downloading -> {
                Text(stringResource(R.string.model_downloading))
                LinearProgressIndicator({ model.done }, Modifier.fillMaxWidth())
            }
            Model.Loading -> Row(
                horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically,
            ) {
                CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                Text(stringResource(R.string.model_loading))
            }
            is Model.Failed -> {
                Text(stringResource(R.string.model_failed))
                Text(model.reason, style = MaterialTheme.typography.bodySmall, color = Colors.onSurfaceVariant, maxLines = 3)
                OutlinedButton(studio::downloadModel) { Text(stringResource(R.string.try_again)) }
            }
            Model.Ready -> Unit
        }
    }
}

// ---- controls ----

@Composable
private fun Controls(studio: Studio, actions: Actions, wide: Boolean, modifier: Modifier) =
    Box(modifier.background(Panel).padding(12.dp), contentAlignment = Alignment.Center) {
        val exporting = studio.job as? Job.Exporting
        // Keeps its place, so the pictures do not jump when an export starts.
        Column(
            Modifier.widthIn(max = 460.dp).alpha(if (exporting == null) 1f else 0f),
            Arrangement.spacedBy(10.dp), Alignment.CenterHorizontally,
        ) {
            Framing(studio, enabled = exporting == null)
            Buttons(studio, actions, wide)
        }
        if (exporting != null) {
            Column(
                Modifier.widthIn(max = 460.dp).fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally,
            ) {
                Text(stringResource(R.string.exporting))
                LinearProgressIndicator({ exporting.done }, Modifier.fillMaxWidth())
                OutlinedButton(studio::cancelExport) { Text(stringResource(R.string.cancel)) }
            }
        }
    }

@Composable
private fun ColumnScope.Framing(studio: Studio, enabled: Boolean) {
    Segments(Aspect.entries, studio.aspect, { it.label }, enabled && studio.job == Job.Idle, studio::chooseAspect)
    Segments(listOf(1.0, 1.5, 2.0), studio.zoom, { if (it == 1.5) "1.5×" else "${it.toInt()}×" }, enabled, studio::chooseZoom)
    FilledTonalButton(studio::followAutomatically, Modifier.fillMaxWidth(), enabled = enabled && studio.followsTap) {
        Icon(painterResource(R.drawable.ic_person), null, Modifier.size(20.dp))
        Text(stringResource(R.string.follow_auto), Modifier.padding(start = 8.dp), maxLines = 1)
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

@Composable
private fun Buttons(studio: Studio, actions: Actions, wide: Boolean) = Row(
    Modifier.widthIn(max = 360.dp).fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically,
) {
    val idle = studio.job == Job.Idle
    Round(R.drawable.ic_video, R.string.open_video, idle, actions.openVideo)
    Box(Modifier.height(72.dp), contentAlignment = Alignment.Center) {
        when {
            studio.job == Job.Saving -> CircularProgressIndicator()
            studio.source == Source.Clip -> {
                val label = stringResource(R.string.save_video)
                Button(studio::exportClip, Modifier.height(48.dp).semantics { contentDescription = label }, enabled = idle) {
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
    modifier.padding(top = 40.dp, start = 24.dp, end = 24.dp).background(Color(0xF02B323D), CircleShape)
        .padding(horizontal = 16.dp, vertical = 10.dp).semantics { liveRegion = LiveRegionMode.Polite },
    textAlign = TextAlign.Center,
)
