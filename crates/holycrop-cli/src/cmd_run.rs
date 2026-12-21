//! `holycrop-cli run`: export a file / VOD clip, or reframe a live source.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use clap::Args;
use holycrop_core::export::{ExportRequest, export};
use holycrop_core::geometry::{AspectRatio, Size};
use holycrop_core::live::{FrameSink, LiveConfig, LivePipeline, RecorderSink, ThreadedSink};
use holycrop_core::media::ffmpeg::{FfmpegTools, MediaInput};
use holycrop_core::media::ytdlp::format_expression;
use holycrop_core::media::{ClipRange, MediaUrl, UrlKind};
use holycrop_core::profile::Profile;
use holycrop_core::source::{CaptureStatus, SourceSpec, open_source_for};

use crate::context::{CliInput, Context, hms, load_profile};
use crate::sinks::{SinkArgs, build_sinks};

#[derive(Debug, Args)]
pub struct RunArgs {
    /// File path, URL (YouTube/Twitch/HLS/RTSP/SRT/…) or `camera:<device id>`.
    #[arg(long, short)]
    pub input: String,
    /// Clip start (`HH:MM:SS`, `MM:SS` or seconds).
    #[arg(long)]
    pub start: Option<String>,
    /// Clip end.
    #[arg(long)]
    pub end: Option<String>,
    /// Profile file (`.holycrop.json`).
    #[arg(long)]
    pub profile: Option<PathBuf>,
    /// Tracking preset when no profile is given (stage-speaker, live-band, desk-podcast, fast-action, edited-video).
    #[arg(long)]
    pub preset: Option<String>,
    /// Detector model id or `.onnx` path (`none` = fixed framing without AI).
    #[arg(long)]
    pub model: Option<String>,
    /// Output shape: 9:16, 4:5, 3:4, 1:1, 16:9, 4:3, 21:9 or free (the Red Zone itself).
    #[arg(long, value_parser = parse_aspect)]
    pub aspect: Option<AspectRatio>,
    /// Fixed output resolution such as 1920x1080 (sets the shape too).
    #[arg(long, value_parser = parse_resolution)]
    pub resolution: Option<Size>,
    /// Output video for exports (default: `<input>_<WxH>.mp4` in the current directory).
    #[arg(long, short)]
    pub output: Option<PathBuf>,
    /// Also write a debug-overlay video next to the export.
    #[arg(long)]
    pub debug_overlay: bool,
    /// Treat a file or VOD as a live source (real-time playback into the live outputs).
    #[arg(long)]
    pub live: bool,
    /// Record the live vertical output to this file.
    #[arg(long)]
    pub record: Option<PathBuf>,
    /// Stop live mode after this many seconds.
    #[arg(long)]
    pub duration: Option<f64>,
    #[command(flatten)]
    pub sinks: SinkArgs,
}

pub fn run(ctx: &Context, args: &RunArgs) -> Result<()> {
    let tools = ctx.tools()?;
    let mut profile = load_profile(
        args.profile.as_deref(),
        args.preset.as_deref(),
        args.model.as_deref(),
    )?;
    if let Some(aspect) = args.aspect {
        profile.aspect = aspect;
        profile.output.resolution = None;
    }
    if args.resolution.is_some() {
        profile.output.resolution = args.resolution;
    }
    let clip = ClipRange::from_timecodes(args.start.as_deref(), args.end.as_deref())?;
    match CliInput::parse(&args.input)? {
        CliInput::Camera(device) => {
            let spec = SourceSpec::Camera {
                device,
                width: None,
                height: None,
                fps: None,
            };
            run_live(ctx, &tools, &spec, profile, args)
        }
        CliInput::File(path) => {
            if args.live {
                let spec = SourceSpec::File {
                    path,
                    clip,
                    looped: false,
                };
                return run_live(ctx, &tools, &spec, profile, args);
            }
            let input = MediaInput::file(&path)?;
            run_export(ctx, &tools, input, clip, &path_stem(&path), profile, args)
        }
        CliInput::Url(url) => match url.kind() {
            UrlKind::Stream => run_live(
                ctx,
                &tools,
                &SourceSpec::Stream {
                    url: url.as_str().to_owned(),
                },
                profile,
                args,
            ),
            UrlKind::Page => run_online(ctx, &tools, &url, clip, profile, args),
            _ if args.live => run_live(
                ctx,
                &tools,
                &SourceSpec::Stream {
                    url: url.as_str().to_owned(),
                },
                profile,
                args,
            ),
            _ => {
                let stem = url_stem(&url);
                run_export(
                    ctx,
                    &tools,
                    MediaInput::Url(url),
                    clip,
                    &stem,
                    profile,
                    args,
                )
            }
        },
    }
}

fn run_online(
    ctx: &Context,
    tools: &FfmpegTools,
    url: &MediaUrl,
    clip: Option<ClipRange>,
    profile: Profile,
    args: &RunArgs,
) -> Result<()> {
    let ytdlp = ctx
        .ytdlp(Some(tools))
        .context("yt-dlp is needed for online links; run `holycrop-cli resolver install`")?;
    let media = ytdlp.probe(url)?;
    eprintln!(
        "{}{}",
        media.title,
        if media.is_live { "  [LIVE]" } else { "" }
    );
    if media.is_live || args.live {
        let spec = SourceSpec::Online {
            url: url.as_str().to_owned(),
            format: None,
        };
        return run_live(ctx, tools, &spec, profile, args);
    }
    let cache = ctx.cache()?;
    let cached = cache.path_for(&format!("{}|{clip:?}", url.as_str()), "mp4");
    if !cached.is_file() {
        eprintln!(
            "Downloading{}…",
            clip.map(|c| format!(
                " clip {}–{}",
                hms(c.start_sec),
                c.end_sec.map_or_else(|| String::from("end"), hms)
            ))
            .unwrap_or_default()
        );
        let mut last = Instant::now();
        ytdlp.download(
            url,
            &format_expression(Some(1080), None),
            clip,
            &cached,
            &ctx.stop,
            |pct| {
                if last.elapsed() >= Duration::from_secs(1) {
                    eprintln!("  download {pct:5.1}%");
                    last = Instant::now();
                }
            },
        )?;
    }
    let input = MediaInput::file(&cached)?;
    run_export(ctx, tools, input, None, &media.title, profile, args)
}

fn run_export(
    ctx: &Context,
    tools: &FfmpegTools,
    input: MediaInput,
    clip: Option<ClipRange>,
    stem: &str,
    profile: Profile,
    args: &RunArgs,
) -> Result<()> {
    if args.record.is_some() || args.sinks.any() {
        bail!(
            "--record and live outputs apply to live sources; add --live to play this input in real time"
        );
    }
    let output = args.output.clone().unwrap_or_else(|| {
        let name = holycrop_core::batch::sanitize_file_name(&format!("{stem}_{}", {
            let size = profile.nominal_output_size();
            format!("{}x{}", size.width, size.height)
        }));
        PathBuf::from(name)
    });
    let detector = ctx.detector(&profile)?;
    eprintln!(
        "Exporting {} → {} ({})",
        input.describe(),
        output.display(),
        detector.name()
    );
    let request = ExportRequest {
        input,
        clip,
        profile,
        output,
        debug_overlay: args.debug_overlay,
    };
    let summary = export(tools, &request, detector, &ctx.stop, |p| {
        let pct = p
            .percent
            .map_or_else(|| String::from("   ?"), |v| format!("{v:5.1}%"));
        let eta = p
            .eta_sec
            .map_or_else(String::new, |s| format!("  ETA {}", hms(f64::from(s))));
        eprintln!("  {pct}  {:5.1} fps{eta}", p.fps);
    })?;
    println!(
        "Exported {} ({} frames, {} → {}×{}, {}, {:.1}s)",
        summary.output.display(),
        summary.frames,
        hms(summary.duration_sec),
        summary.output_size.width,
        summary.output_size.height,
        summary.encoder.label(),
        summary.elapsed_sec
    );
    if let Some(debug) = summary.debug_output {
        println!("Debug overlay: {}", debug.display());
    }
    Ok(())
}

fn run_live(
    ctx: &Context,
    tools: &FfmpegTools,
    spec: &SourceSpec,
    profile: Profile,
    args: &RunArgs,
) -> Result<()> {
    let ytdlp = ctx.ytdlp(Some(tools));
    let opener = open_source_for(spec, tools, ytdlp.as_ref(), Some(profile.capture_target()))?;
    let mut sinks: Vec<Box<dyn FrameSink>> = build_sinks(&args.sinks, tools, &profile)?;
    if let Some(path) = &args.record {
        let encoder = tools.choose_encoder(profile.output.encoder);
        let recorder = RecorderSink::new(
            tools.clone(),
            path.clone(),
            60.0,
            encoder,
            profile.output.bitrate_kbps,
        );
        sinks.push(Box::new(ThreadedSink::new(Box::new(recorder))));
    }
    if sinks.is_empty() {
        bail!(
            "live mode needs an output: --record FILE, --srt-out, --udp-out, --rtmp-out or a platform sink (see --help)"
        );
    }
    let detector = ctx.detector(&profile)?;
    let names: Vec<String> = sinks.iter().map(|s| s.name().to_owned()).collect();
    eprintln!(
        "Live: {} → {} ({}) — Ctrl-C to stop",
        spec_label(spec),
        names.join(", "),
        detector.name()
    );
    let pipeline = LivePipeline::start(opener, detector, profile, sinks, LiveConfig::default());
    let started = Instant::now();
    let mut last_report = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if ctx.stop.load(Ordering::Relaxed)
            || args
                .duration
                .is_some_and(|d| started.elapsed().as_secs_f64() >= d)
        {
            break;
        }
        match pipeline.capture_status() {
            CaptureStatus::Ended => {
                eprintln!("Source ended.");
                break;
            }
            CaptureStatus::Failed { reason } => {
                pipeline.stop();
                bail!("source failed: {reason}");
            }
            _ => {}
        }
        if last_report.elapsed() >= Duration::from_secs(2) {
            last_report = Instant::now();
            let t = pipeline.telemetry();
            eprintln!(
                "  {}  capture {:4.1} fps  AI {:4.1} Hz {:5.1} ms  render {:4.1} ms  out {:4.1} fps  {}",
                pipeline.capture_status().label(),
                t.capture_fps,
                t.analysis_hz,
                t.inference_ms,
                t.render_ms,
                t.output_fps,
                t.lock_status
                    .map_or("idle", holycrop_core::subject::LockStatus::label)
            );
        }
    }
    pipeline.stop();
    if let Some(path) = &args.record {
        println!("Recording: {}", path.display());
    }
    Ok(())
}

fn spec_label(spec: &SourceSpec) -> String {
    match spec {
        SourceSpec::Camera { device, .. } => format!("camera {device}"),
        SourceSpec::File { path, .. } => path.display().to_string(),
        SourceSpec::Stream { url } | SourceSpec::Online { url, .. } => {
            MediaUrl::parse(url).map_or_else(|_| String::from("<url>"), |u| u.redacted())
        }
    }
}

fn path_stem(path: &Path) -> String {
    path.file_stem().map_or_else(
        || String::from("video"),
        |s| s.to_string_lossy().into_owned(),
    )
}

fn url_stem(url: &MediaUrl) -> String {
    let redacted = url.redacted();
    let path = redacted.split(['?', '#']).next().unwrap_or_default();
    let last = path.rsplit('/').next().unwrap_or_default();
    let stem = last.rsplit_once('.').map_or(last, |(s, _)| s);
    if stem.is_empty() {
        String::from("video")
    } else {
        stem.to_owned()
    }
}

fn parse_aspect(text: &str) -> Result<AspectRatio, String> {
    AspectRatio::ALL
        .into_iter()
        .find(|a| a.label().eq_ignore_ascii_case(text.trim()))
        .ok_or_else(|| String::from("use 9:16, 4:5, 3:4, 1:1, 16:9, 4:3, 21:9 or free"))
}

fn parse_resolution(text: &str) -> Result<Size, String> {
    let (w, h) = text
        .trim()
        .split_once(['x', 'X', '×'])
        .ok_or_else(|| String::from("use WIDTHxHEIGHT, e.g. 1920x1080"))?;
    let side = |v: &str| {
        v.trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (16..=7680).contains(n))
            .ok_or_else(|| String::from("each side must be 16..=7680 pixels"))
    };
    Ok(Size::new(side(w)?, side(h)?))
}

#[cfg(test)]
mod shape_tests {
    use super::*;

    #[test]
    fn parses_aspects_and_resolutions() {
        assert_eq!(parse_aspect("16:9"), Ok(AspectRatio::Landscape16x9));
        assert_eq!(parse_aspect("FREE"), Ok(AspectRatio::Free));
        assert!(parse_aspect("2:1").is_err());
        assert_eq!(parse_resolution("1920x1080"), Ok(Size::new(1920, 1080)));
        assert!(parse_resolution("10x10").is_err());
        assert!(parse_resolution("1920").is_err());
    }
}
