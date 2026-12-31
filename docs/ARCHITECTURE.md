# Holy Crop architecture

Holy Crop is a Rust workspace with a Tauri v2 desktop shell and a Svelte 5 UI. Every
frame-level decision lives in GUI-free crates, so the desktop app, the headless CLI and the
Docker worker run exactly the same engine.

```
crates/holycrop-core      engine: sources, URL resolver, inference, tracking, gimbal, export, batch
crates/holycrop-outputs   sinks: Syphon, Spout2, v4l2loopback, shared memory, SRT/UDP/RTMP + OBS WebSocket v5
crates/holycrop-cli       headless binary (info, run, batch, probe, devices, resolver, profile, models)
crates/holycrop-mobile    the engine for the phone apps: C (iOS) and JNI (Android) interfaces
apps/desktop/src-tauri      Tauri shell: IPC commands, preview streaming, tray, notifications, updater
apps/desktop/ui             Svelte 5 + Tailwind UI (Simple / Pro modes)
apps/mobile                 native iPhone and Android apps, see MOBILE.md
obs-plugin/                 optional OBS source reading the shared-memory ring
apps/virtual-camera/macos   CoreMediaIO camera extension reading the same ring (needs signing)
docker/                     model forge (ONNX export) and headless worker images
```

## The Dual-Frame model

| Layer | Stored as | Meaning |
|---|---|---|
| Input canvas | `W × H` pixels | Whatever the source delivers (720p, 1080p, 4K, portrait phones…). |
| Red Zone | `NormRect` in `0..=1` | The stage. Only detections whose centre lies inside it are considered. |
| Green viewport | resolved per source | The vertical crop the virtual gimbal moves. |

`ViewportGeometry::resolve(canvas, zone, aspect)`:

* `crop_h = floor_even(red_h)`, `crop_w = round_even(crop_h × aspect)` (9:16 default; 4:5, 3:4, 1:1).
* When the zone is narrower than that, the crop becomes width-limited: `crop_w = floor_even(red_w)`,
  `crop_h = round_even(crop_w / aspect)`, and it gains vertical travel (the gimbal's headroom
  parameter positions the subject).
* Pan rails: `x ∈ [red_x, red_x + red_w − crop_w]`, `y ∈ [red_y, red_y + red_h − crop_h]`.
* Output frames are always even-sized (yuv420 encoders).

Profiles, queues and manifests store only normalized values, so one `.holycrop.json` fits
every resolution. The UI ports the same maths (`apps/desktop/ui/src/lib/geometry.ts`) to draw
the exact viewport the engine will use.

## Live threading model

```
 capture thread ──► LatestSlot<Frame> ──┬──► tracker thread (20–30 Hz) ──► LatestSlot<TargetState>
 (camera / FFmpeg)    newest frame wins  │      crop to Red Zone, infer, ByteTrack,         │
                                         │      subject lock, scene cuts                     │
                                         └──► render thread (60 FPS) ◄──────────────────────┘
                                                gimbal step (< 0.5 ms), crop + scale
                                                ├─► sinks (each slow sink on its own ThreadedSink)
                                                ├─► LatestSlot<Frame> (vertical preview)
                                                └─► LatestSlot<RectF> (viewport overlay)
```

* `LatestSlot` is an `ArcSwapOption`: writers replace, readers take the newest value, nothing
  queues. A slow stage can drop frames but never stall a faster one.
* `LatestFrameGrabber` reconnects with backoff, skips warm-up blank frames (DSLR utilities send
  black/"camera not detected" frames for the first seconds) and reports `CaptureStatus`.
* `LivePipeline::replace_sinks` swaps outputs on the render thread without reopening the source
  (preview → live output → stop output keeps the camera and the tracker lock). Replaced sinks
  are closed on the caller's thread so a recording is finalized before the call returns.
* Sinks that report `Disconnected` are dropped; other errors are counted in telemetry.

## Tracking pipeline

1. **Detector** (`detect`): ONNX Runtime through `ort` with CoreML (macOS), DirectML (Windows),
   CUDA/OpenVINO (opt-in features) or CPU. YOLO outputs are decoded whether channels-first,
   channels-last or end-to-end; images are letterboxed (pad 114). Models with a fixed square
   input override the configured size. `none` selects `FixedFramingDetector` (no AI).
2. **Tracker** (`track`): ByteTrack-style two-stage association with a Kalman filter over
   `(cx, cy, aspect, h)` and Hungarian assignment.
3. **Subject selection** (`subject`): automatic strategy, click-to-lock (track id or point),
   outfit colour lock (HSV range + torso coverage), appearance re-identification after
   occlusions, switch margin/dwell hysteresis, and fallback actions (hold, return to centre,
   next subject, home anchor).
   **Cast** (`cast`): up to six people picked with Shift-click, each with its own track binding
   and appearance signature, re-identified independently and never sharing a track. Every
   member has an activity score computed from the picture only: luminance change on a 12×16
   grid inside the box (motion), speed in body heights per second, box growth (stepping
   forward), scaled by the box's brightness relative to the Red Zone (stage light), smoothed
   with a 0.6 s time constant. `SwitchPolicy` decides who is on screen: *Director* (cues only),
   *Priority* (highest-priority visible member, with a takeover delay) or *Activity* (member 1
   unless another member is `activity_margin`× more active for `activity_dwell_ms`; back to
   member 1 after `return_after_ms` of calm). Manual cues pause the policy for
   `manual_hold_ms`. A switch further than `cut_distance` × zone width snaps instead of
   panning, and two members who fit in 85 % of the crop width are framed together (two-shot)
   without changing the crop size. Saved casts (`subject.cast.members`) start as named
   placeholders that Shift-clicks fill in order.
4. **Scene cuts** (`scene_cut`): histogram + thumbnail distance; a cut snaps the gimbal and
   re-identifies the subject by appearance.
5. **Virtual gimbal** (`gimbal`): per-axis PID with feed-forward, a hysteresis dead zone,
   braking-aware speed and acceleration limits, and a slower glide for fallback moves.

## Offline export and batch

* `export::export` reads frames through FFmpeg (rawvideo pipes), runs the same analyzer and
  gimbal deterministically per frame, and writes through `FfmpegWriter` (hardware encoder
  self-tested at startup: VideoToolbox, NVENC, AMF, Quick Sync, VA-API, else x264). Audio is
  passed through or re-encoded; output is written to `*.partial.mp4` and renamed when complete.
* `BatchEngine` persists `queue.json` after every state change, prefetches the next online item
  while the current one encodes, retries transient failures with backoff, never overwrites
  files (`unique_path`), marks running items `interrupted` on restart for resume, and writes
  `batch-report.json`.

## Inputs and the URL resolver

* `SourceSpec` (`camera`, `file`, `stream`, `online`) → `open_source` → a `SourceOpener` the
  grabber can call again on reconnect. Online pages are resolved through yt-dlp on every
  (re)connect, so expiring stream URLs are refreshed automatically.
* `MediaUrl` allowlists `http`, `https`, `rtsp`, `rtsps`, `srt`, `rtmp`, `rtmps`; anything else
  (`file:`, `javascript:` …) is rejected before it reaches a tool.
* `ffmpeg` and `yt-dlp` are spawned with `std::process::Command` and explicit argument vectors,
  with `--` before every URL. No shell is ever involved.
* The managed yt-dlp is downloaded from the official release and verified against its
  `SHA2-256SUMS` before it is used. Session secrets (cookies-from-browser, extra headers) live
  in memory only, have a redacting `Debug`, and are never serialized.

## Camera capture

Capture devices come from two backends (`source::devices`):

* **FFmpeg device demuxers**: AVFoundation (macOS), DirectShow (Windows), V4L2 (Linux).
* **Native** capture through nokhwa (Media Foundation / V4L2 / AVFoundation).

Devices with the same name are listed once. On macOS the FFmpeg devices come first, because
nokhwa gives up on any camera that also advertises an H.264 (`avc1`) format, and most virtual
and phone cameras (Continuity Camera, Webcam Plus, EOS Webcam Utility, OBS Virtual Camera) do.
Elsewhere native devices come first.

AVFoundation needs two extra steps:

1. **Addressed by name.** FFmpeg's device indexes reorder between calls as devices come and go,
   so a device id is `ffmpeg:avfoundation:<name>` (falling back to the index when the name is
   ambiguous, contains `:` or is a bare number). The `[uid:…]` suffix FFmpeg 8+ prints is
   stripped from names.
2. **Mode negotiation.** AVFoundation opens a device only in one of its own modes (an iPhone via
   Webcam Plus may offer nothing but 1080p60). `FfmpegTools::avfoundation_modes` asks for an
   impossible frame rate, parses the "Supported modes" list FFmpeg prints, and
   `DeviceMode::choose` picks the closest size and clamps the frame rate into that mode. The UI's
   *Capture format* picker lists the same modes (`camera_modes` command) with *Auto* as default.

Camera permission comes from the app bundle (`NSCameraUsageDescription` in
`apps/desktop/src-tauri/Info.plist`); the FFmpeg sidecars inherit it as child processes. When a
source drops, the grabber reconnects with backoff, and the UI banner shows the reason.

## AI models

`ModelManifest::builtin()` ships a catalog of downloadable detectors (YOLOX-Nano and YOLOX-Tiny,
Apache-2.0, from Megvii's official release, verified by size and SHA-256) that is merged with any
user manifest. `download_model` streams progress to the UI (`model://progress`). YOLOX models are
fed BGR in 0–255 with 114 padding, and decoded from their strided grid outputs
(`OutputLayout::Yolox`); Ultralytics YOLO models use the channels-first or channels-last layouts.
Until a model is installed, the engine falls back to fixed framing instead of failing.

## Bundled FFmpeg

Installers ship an LGPL FFmpeg built by `scripts/build-ffmpeg.sh` as the sidecars
`holycrop-ffmpeg` / `holycrop-ffprobe` (separate programs, never linked):

* **Lookup** (`FfmpegTools::locate`): `HOLYCROP_FFMPEG` / `HOLYCROP_FFPROBE`, then the bundled
  sidecars next to the app executable (never searched on `PATH`), then a system `ffmpeg`. The
  desktop setting *Use the FFmpeg installed on this computer* skips the sidecars.
* **Contents**: the newest stable FFmpeg at build time (GPG-verified source), dav1d, OpenH264,
  libsrt (+ Mbed TLS for SRT encryption), NVENC headers (Windows/Linux) and AMF headers (Windows).
  It is configured with `--disable-gpl --disable-nonfree --enable-version3 --disable-autodetect`,
  so the binaries depend only on OS libraries. The script refuses to finish unless FFmpeg reports
  an LGPL licence, and ships the licence texts of exactly the components it linked.
* **TLS**: SecureTransport (macOS) and Schannel (Windows) use the OS trust store; the Linux build
  uses a static OpenSSL 3 LTS, and every FFmpeg process the engine starts on Linux gets
  `SSL_CERT_FILE` pointing at the distribution's CA bundle (`system_ca_bundle`), which also covers
  nested HLS/DASH requests.
* **Encoders**: hardware first (VideoToolbox, NVENC, AMF, Quick Sync, VA-API), then x264 when the
  FFmpeg in use has it (system builds), then OpenH264 — each candidate is self-tested once per
  session and the result cached.
* **Releases**: `.github/workflows/ffmpeg.yml` builds all four targets (cached per FFmpeg version
  and script hash) and runs weekly against the newest FFmpeg; `release.yml` bundles the artifacts
  through `scripts/release-config.mjs` (`externalBin` + `licenses/ffmpeg/`).

## Outputs

| Sink | Platform | Transport |
|---|---|---|
| Syphon | macOS | Metal texture share (Syphon.framework loaded at runtime from the app bundle) |
| Spout2 | Windows | D3D11 shared texture, native Spout 2.007 protocol |
| v4l2loopback | Linux | `VIDIOC_S_FMT` + I420 writes to `/dev/videoN` |
| Shared memory | all | seqlock ring (POSIX shm / Windows file mapping) for the OBS plugin and virtual camera |
| SRT / UDP / RTMP | all | FFmpeg encoder process fed through a pipe |

`holycrop_outputs::obs` implements OBS WebSocket v5 (auth
`base64(sha256(base64(sha256(password + salt)) + challenge))`) to create the matching OBS input
in the current scene and fit it to the canvas.

## Desktop shell

* **Commands** (`src/commands`): live sessions (`start_live`, `set_outputs`, `stop_live`,
  `lock_command`, profile edits), media (`probe_input`, `grab_frame`, `start_export`), batch
  queue control and system information. Errors reach the UI as plain user-facing strings.
* **Events**: `live://state` (~15 Hz overlay + telemetry), `export://event`, `batch://event`,
  `resolver://progress`, `update://progress`, `app://open-manual`, `app://check-updates`.
* **Preview**: a Tauri `Channel` carries `[tag u8][width u32][height u32][JPEG]` messages for
  the wide source (≤ 960×540) and the vertical output (≤ 360×640).
* **State**: settings (`settings.json`), the working profile (autosaved as
  `profiles/current.holycrop.json`) and the batch engine. OBS passwords and stream secrets
  are kept in memory only.
* **Startup**: the main window is created hidden and shown when the UI reports its first real
  frame (`ui_ready`), with a 4-second fallback, so the window never flashes a half-drawn layout.
* **OS integration**: tray / menu bar status and controls, close-to-tray while busy,
  rate-limited notifications, wake lock during live output and batch runs, single instance,
  and the updater (registered only when a release build injects its signing key).

TypeScript mirrors of the IPC types live in `apps/desktop/ui/src/lib/types.ts`; tagged enums use
`rename_all_fields = "camelCase"` so every field crosses the bridge in camelCase.

## Configuration files

All documents carry a `schemaVersion` and go through `schema::upgrade`, which applies ordered
migrations and refuses files written by a newer version:

| File | Type |
|---|---|
| `*.holycrop.json` | `ProfileDocument` (JSON Schema in `schemas/profile.v1.schema.json`) |
| `queue.json` | `QueueDocument` |
| batch manifests | `Manifest` |
| `models-manifest.json` | `ModelManifest` (SHA-256 per model) |

Writes go through `fsutil::write_atomic` (temp file + rename).

## ONNX Runtime per platform

| Target | `ort` features |
|---|---|
| macOS arm64 | `download-binaries`, `tls-rustls`, `coreml` |
| macOS x86_64 | `load-dynamic`, `coreml` (ONNX Runtime ≥ 1.17 dylib via `ORT_DYLIB_PATH` or next to the binary) |
| Windows | `download-binaries`, `tls-rustls`, `directml` |
| Linux | `download-binaries`, `tls-rustls` |
| iOS | `download-binaries`, `tls-rustls`, `coreml` |
| Android | `download-binaries`, `tls-rustls`, `nnapi` (only picks the prebuilt archive; inference runs on the CPU) |

## Testing

* `cargo test --workspace` covers geometry, gimbal physics, tracking, subject locking, scene
  cuts, URL validation (including malicious inputs), filename sanitization, schema migrations,
  batch persistence/resume, FFmpeg round trips (skipped when FFmpeg is absent), shared-memory
  rings across processes, a mock OBS WebSocket server and Syphon publishing.
* `pnpm run check` runs svelte-check, ESLint and Prettier on the UI.
* CI runs both on macOS, Windows and Linux (`.github/workflows/ci.yml`).
