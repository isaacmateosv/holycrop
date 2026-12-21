//! Turning a [`SourceSpec`] into a reconnecting [`SourceOpener`].

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::devices::{CaptureDevice, DeviceBackend};
use super::{FrameSource, SourceError, SourceOpener, SourceSpec};
use crate::frame::Frame;
use crate::geometry::Size;
use crate::media::ffmpeg::{
    DeviceInput, DeviceMode, FfmpegReader, FfmpegTools, MediaInput, ReaderOptions,
};
use crate::media::url::MediaUrl;
use crate::media::ytdlp::{YtDlp, format_expression};
use crate::media::{ClipRange, MediaError};

/// Frames decoded by FFmpeg: files, network streams, devices and resolved online links.
pub struct FfmpegSource {
    reader: FfmpegReader,
    description: String,
    /// Restart state for looping file playback.
    looping: Option<Loop>,
    /// Automatic camera mode: steps down when the device cannot keep up.
    pace: Option<PaceCheck>,
}

/// Measures a camera's real frame rate right after it starts. A device that delivers far
/// fewer frames than its mode promises (a phone on a USB 2 cable asked for uncompressed
/// 1080p, for example) lowers the resolution cap and drops the session, so the next connection
/// picks a smaller mode.
struct PaceCheck {
    cap: Arc<Mutex<Option<u32>>>,
    height: u32,
    nominal_fps: f64,
    first: Option<Instant>,
    frames: u32,
}

/// How long the real frame rate is measured after the first frame.
const PACE_WINDOW: Duration = Duration::from_secs(4);

impl PaceCheck {
    /// `Err` when the device is too slow for its mode.
    fn frame(&mut self) -> Result<bool, SourceError> {
        let first = *self.first.get_or_insert_with(Instant::now);
        self.frames += 1;
        let elapsed = first.elapsed();
        if elapsed < PACE_WINDOW {
            return Ok(false);
        }
        let fps = f64::from(self.frames) / elapsed.as_secs_f64();
        if fps >= (self.nominal_fps * 0.4).max(5.0) {
            return Ok(true);
        }
        let mut cap = self.cap.lock().unwrap_or_else(PoisonError::into_inner);
        if cap.is_none_or(|c| self.height < c) {
            *cap = Some(self.height);
        }
        tracing::warn!(
            height = self.height,
            fps,
            nominal = self.nominal_fps,
            "camera cannot keep up with this mode; trying a smaller one"
        );
        Err(SourceError::Camera(format!(
            "only {fps:.1} of {:.0} fps at {}p; trying a smaller capture size",
            self.nominal_fps, self.height
        )))
    }
}

struct Loop {
    tools: FfmpegTools,
    input: MediaInput,
    options: ReaderOptions,
}

impl FfmpegSource {
    fn new(reader: FfmpegReader, description: String, looping: Option<Loop>) -> Self {
        Self {
            reader,
            description,
            looping,
            pace: None,
        }
    }
}

impl FrameSource for FfmpegSource {
    fn interrupt_handle(&self) -> Option<super::Interrupt> {
        Some(self.reader.interrupt_handle())
    }

    fn describe(&self) -> String {
        self.description.clone()
    }

    fn size(&self) -> Size {
        self.reader.size()
    }

    fn fps(&self) -> f64 {
        self.reader.fps()
    }

    fn next_frame(&mut self) -> Result<Option<Frame>, SourceError> {
        match self.reader.read_frame()? {
            Some(frame) => {
                if let Some(pace) = self.pace.as_mut()
                    && pace.frame()?
                {
                    self.pace = None;
                }
                Ok(Some(frame))
            }
            None => match &self.looping {
                Some(lp) => {
                    self.reader = FfmpegReader::spawn(
                        &lp.tools,
                        &lp.input,
                        self.reader.size(),
                        self.reader.fps(),
                        &lp.options,
                    )?;
                    Ok(self.reader.read_frame()?)
                }
                None => Ok(None),
            },
        }
    }
}

fn ffmpeg_source(
    tools: &FfmpegTools,
    input: &MediaInput,
    options: ReaderOptions,
    looped: bool,
) -> Result<FfmpegSource, SourceError> {
    let info = tools.probe(input)?;
    let reader = FfmpegReader::spawn(tools, input, info.size(), info.fps, &options)?;
    let looping = looped.then(|| Loop {
        tools: tools.clone(),
        input: input.clone(),
        options: options.clone(),
    });
    Ok(FfmpegSource::new(reader, input.describe(), looping))
}

fn reader_source(
    tools: &FfmpegTools,
    input: &MediaInput,
    options: ReaderOptions,
    looped: bool,
) -> Result<Box<dyn FrameSource>, SourceError> {
    Ok(Box::new(ffmpeg_source(tools, input, options, looped)?))
}

/// Builds an opener for `spec`. Cheap checks (URL syntax, file existence, tool availability)
/// run now so the UI gets immediate feedback; each call of the opener then (re)connects —
/// re-probing streams and re-resolving online links, which refreshes expired signed URLs.
pub fn open_source(
    spec: &SourceSpec,
    tools: &FfmpegTools,
    ytdlp: Option<&YtDlp>,
) -> Result<SourceOpener, SourceError> {
    open_source_for(spec, tools, ytdlp, None)
}

/// [`open_source`] for a known output: a camera on automatic capture format opens in the
/// smallest mode that covers `capture_target` (see [`crate::profile::Profile::capture_target`])
/// instead of the mode closest to 1080p.
pub fn open_source_for(
    spec: &SourceSpec,
    tools: &FfmpegTools,
    ytdlp: Option<&YtDlp>,
    capture_target: Option<Size>,
) -> Result<SourceOpener, SourceError> {
    let tools = tools.clone();
    match spec {
        SourceSpec::File { path, clip, looped } => {
            let input = MediaInput::file(path)?;
            let options = ReaderOptions {
                clip: *clip,
                realtime: true,
                ..ReaderOptions::default()
            };
            let looped = *looped;
            Ok(Box::new(move || {
                reader_source(&tools, &input, options.clone(), looped)
            }))
        }
        SourceSpec::Stream { url } => {
            let url = MediaUrl::parse(url).map_err(MediaError::from)?;
            if url.needs_resolver() {
                return Err(SourceError::Unsupported(String::from(
                    "this is a web page link; add it as an online link instead",
                )));
            }
            let input = MediaInput::Url(url);
            let options = ReaderOptions {
                low_latency: true,
                realtime: !input.is_live(),
                ..ReaderOptions::default()
            };
            Ok(Box::new(move || {
                reader_source(&tools, &input, options.clone(), false)
            }))
        }
        SourceSpec::Online { url, format } => {
            let url = MediaUrl::parse(url).map_err(MediaError::from)?;
            let ytdlp = ytdlp.cloned().ok_or(MediaError::ToolNotFound {
                tool: "yt-dlp",
                env_var: "HOLYCROP_YTDLP",
            })?;
            let format = format
                .clone()
                .unwrap_or_else(|| format_expression(Some(1080), Some(60)));
            Ok(Box::new(move || {
                let media = ytdlp.probe(&url)?;
                let streams = ytdlp.stream_urls(&url, &format)?;
                let stream = streams
                    .into_iter()
                    .next()
                    .ok_or_else(|| MediaError::ToolFailed {
                        tool: "yt-dlp",
                        message: String::from("no stream URL"),
                    })?;
                let input = MediaInput::Url(stream);
                // VODs are paced to real time; live streams pace themselves.
                let options = ReaderOptions {
                    low_latency: media.is_live,
                    realtime: !media.is_live,
                    ..ReaderOptions::default()
                };
                let mut source = ffmpeg_source(&tools, &input, options, false)?;
                source.description = format!("{} ({})", media.title, url.redacted());
                tracing::info!(title = %media.title, live = media.is_live, "opened online source");
                Ok(Box::new(source) as Box<dyn FrameSource>)
            }))
        }
        SourceSpec::Camera {
            device,
            width,
            height,
            fps,
        } => open_camera(device, *width, *height, *fps, capture_target, tools),
    }
}

fn open_camera(
    device: &str,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<u32>,
    capture_target: Option<Size>,
    tools: FfmpegTools,
) -> Result<SourceOpener, SourceError> {
    if let Some(index) = device.strip_prefix("native:") {
        return open_native(index.to_owned(), width, height, fps);
    }
    let size = width.zip(height).map(|(w, h)| Size::new(w, h));
    let capture = CaptureDevice {
        id: device.to_owned(),
        name: device.to_owned(),
        backend: DeviceBackend::Ffmpeg,
    };
    let input = capture
        .ffmpeg_input(Some(f64::from(fps.unwrap_or(30))), size)
        .ok_or_else(|| SourceError::DeviceNotFound(device.to_owned()))?;
    let options = ReaderOptions {
        low_latency: true,
        ..ReaderOptions::default()
    };
    // "Auto" capture format: start with the best mode, step down if the device cannot keep up.
    let cap = size.is_none().then(|| Arc::new(Mutex::new(None::<u32>)));
    Ok(Box::new(move || {
        let below = cap
            .as_ref()
            .and_then(|c| *c.lock().unwrap_or_else(PoisonError::into_inner));
        let input = fit_device_mode(&tools, &input, below, capture_target);
        // A negotiated mode already gives the size and rate, so the capture starts at once
        // instead of waiting for ffprobe to analyse a live camera (slow at 60 fps, and it
        // holds the device while it does).
        if let MediaInput::Device(DeviceInput {
            size: Some(size),
            framerate: Some(fps),
            ..
        }) = &input
        {
            let reader = FfmpegReader::spawn(&tools, &input, *size, *fps, &options)?;
            let mut source = FfmpegSource::new(reader, input.describe(), None);
            source.pace = cap.as_ref().map(|cap| PaceCheck {
                cap: Arc::clone(cap),
                height: size.height,
                nominal_fps: *fps,
                first: None,
                frames: 0,
            });
            return Ok(Box::new(source) as Box<dyn FrameSource>);
        }
        reader_source(&tools, &input, options.clone(), false)
    }))
}

/// AVFoundation opens a device only in one of its own modes (a phone camera may offer nothing
/// but 1080p60), so pick the supported mode closest to the request — below `below` lines when
/// a taller mode turned out too slow.
///
/// With no requested size and a `target`, it takes the smallest mode that covers the target.
fn fit_device_mode(
    tools: &FfmpegTools,
    input: &MediaInput,
    below: Option<u32>,
    target: Option<Size>,
) -> MediaInput {
    let MediaInput::Device(device) = input else {
        return input.clone();
    };
    if device.demuxer != "avfoundation" {
        return input.clone();
    }
    let mut modes = tools.avfoundation_modes(&device.device);
    if let Some(below) = below {
        let smaller: Vec<_> = modes
            .iter()
            .copied()
            .filter(|m| m.size.height < below)
            .collect();
        if !smaller.is_empty() {
            modes = smaller;
        }
    }
    let wanted = device.framerate.unwrap_or(30.0);
    let chosen = match (device.size, target) {
        (None, Some(target)) => DeviceMode::choose_covering(&modes, target, wanted),
        _ => DeviceMode::choose(&modes, device.size, wanted),
    };
    match chosen {
        Some((size, fps)) => {
            tracing::info!(device = %device.device, width = size.width, height = size.height, fps, "capture mode");
            MediaInput::Device(DeviceInput {
                framerate: Some(fps),
                size: Some(size),
                ..device.clone()
            })
        }
        None => input.clone(),
    }
}

#[cfg(feature = "camera")]
fn open_native(
    index: String,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<u32>,
) -> Result<SourceOpener, SourceError> {
    Ok(Box::new(move || {
        let camera = super::camera::CameraSource::open(&index, width, height, fps)?;
        Ok(Box::new(camera) as Box<dyn FrameSource>)
    }))
}

#[cfg(not(feature = "camera"))]
fn open_native(
    _index: String,
    _width: Option<u32>,
    _height: Option<u32>,
    _fps: Option<u32>,
) -> Result<SourceOpener, SourceError> {
    Err(SourceError::Unsupported(String::from(
        "this build has no native camera support; pick an FFmpeg device instead",
    )))
}

/// Duration helper for callers converting clip ranges into progress estimates.
pub fn expected_frames(
    info_duration: Option<f64>,
    clip: Option<ClipRange>,
    fps: f64,
) -> Option<u64> {
    let duration = match clip {
        Some(c) => c.effective_duration(info_duration)?,
        None => info_duration?,
    };
    Some((Duration::from_secs_f64(duration.max(0.0)).as_secs_f64() * fps).round() as u64)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn tools() -> FfmpegTools {
        FfmpegTools::new(
            PathBuf::from("/nonexistent/ffmpeg"),
            PathBuf::from("/nonexistent/ffprobe"),
        )
    }

    #[test]
    fn rejects_bad_specs_before_connecting() {
        let bad_url = SourceSpec::Stream {
            url: String::from("file:///etc/passwd"),
        };
        assert!(matches!(
            open_source(&bad_url, &tools(), None),
            Err(SourceError::Media(MediaError::Url(_)))
        ));
        let page = SourceSpec::Stream {
            url: String::from("https://www.youtube.com/watch?v=x"),
        };
        assert!(matches!(
            open_source(&page, &tools(), None),
            Err(SourceError::Unsupported(_))
        ));
        let online = SourceSpec::Online {
            url: String::from("https://www.youtube.com/watch?v=x"),
            format: None,
        };
        assert!(matches!(
            open_source(&online, &tools(), None),
            Err(SourceError::Media(MediaError::ToolNotFound { .. }))
        ));
        let missing = SourceSpec::File {
            path: PathBuf::from("/definitely/missing.mp4"),
            clip: None,
            looped: false,
        };
        assert!(open_source(&missing, &tools(), None).is_err());
        let device = SourceSpec::Camera {
            device: String::from("ffmpeg:lavfi:testsrc"),
            width: None,
            height: None,
            fps: None,
        };
        assert!(matches!(
            open_source(&device, &tools(), None),
            Err(SourceError::DeviceNotFound(_))
        ));
    }

    #[test]
    fn frame_estimates() {
        assert_eq!(expected_frames(Some(10.0), None, 30.0), Some(300));
        assert_eq!(
            expected_frames(
                Some(10.0),
                Some(ClipRange::new(2.0, Some(4.0)).unwrap()),
                25.0
            ),
            Some(50)
        );
        assert_eq!(expected_frames(None, None, 30.0), None);
    }
}

#[cfg(test)]
mod pace_tests {
    use super::*;

    fn check(frames: u32, cap: &Arc<Mutex<Option<u32>>>) -> PaceCheck {
        PaceCheck {
            cap: Arc::clone(cap),
            height: 1080,
            nominal_fps: 30.0,
            first: Instant::now().checked_sub(PACE_WINDOW + Duration::from_millis(100)),
            frames,
        }
    }

    #[test]
    fn a_camera_that_cannot_keep_up_lowers_the_cap() {
        let cap = Arc::new(Mutex::new(None));
        assert!(check(8, &cap).frame().is_err(), "2 fps of 30 is too slow");
        assert_eq!(*cap.lock().unwrap(), Some(1080));
    }

    #[test]
    fn a_camera_that_keeps_up_is_left_alone() {
        let cap = Arc::new(Mutex::new(None));
        assert!(
            check(110, &cap).frame().unwrap(),
            "27 fps passes and ends the check"
        );
        assert_eq!(*cap.lock().unwrap(), None);
    }
}
