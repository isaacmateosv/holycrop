<p align="center">
  <img src="assets/icon.svg" width="128" height="128" alt="Holy Crop icon">
</p>

# Holy Crop

*Holy crop, it's vertical.*

**Real-time, online and batch AI vertical reframing studio.** Holy Crop takes any wide video
source — cameras, DSLRs, phones, capture cards, local files, online videos and live streams —
lets you draw a **Red Zone** around the stage, and keeps your subject centred in a smooth,
gimbal-like **9:16 Green Frame**. The vertical feed goes straight to OBS Studio (Syphon, Spout2,
v4l2loopback, local SRT), or it exports trimmed vertical clips one at a time or as an overnight
batch queue.

* **Live:** camera → AI tracking → 60 FPS vertical output into OBS with zero-copy texture sharing.
* **Online:** paste a YouTube/Twitch/Vimeo/HLS/RTSP/SRT link; reframe live streams in real time or
  trim and export VOD highlights.
* **Batch:** queue files and links (with in/out times) and let it run overnight — resumable,
  retried, never overwriting, with a JSON report.
* **Simple mode** for operators, **Pro mode** for engineers: AI engine, gimbal physics with a live
  response curve, outfit-colour lock, encoding, outputs, network and batch tuning, telemetry HUD.

## Install

Download the installer for your system from the
[releases page](https://github.com/isaacmateosv/holycrop/releases):

| System | File |
|---|---|
| Mac with Apple Silicon (M1 and newer) | `…_aarch64.dmg` |
| Mac with Intel | `…_x64.dmg` |
| Windows 10/11 | `…_x64-setup.exe` or `…_x64_en-US.msi` |
| Linux | `.AppImage`, `.deb` or `.rpm` |

The macOS builds are not notarized yet: on first launch, open System Settings → Privacy &
Security and click **Open Anyway**. `SHA256SUMS` lists the checksum of every file.

## How it works

```
camera / file / link ──► capture (FFmpeg or native) ──► AI tracker (20–30 Hz)
                                                          detect people inside the Red Zone,
                                                          follow the locked subject
                                   ▼
                     virtual gimbal (60 FPS): smooth pan inside the zone
                                   ▼
          9:16 crop ──► OBS (Syphon / Spout2 / v4l2loopback / plugin) · SRT · recording · export
```

1. You draw the **Red Zone**, the part of the wide picture where the action happens.
2. A YOLOX person detector (downloaded in one click) finds people in that zone; a ByteTrack
   tracker keeps their identities, and you can lock onto one person by clicking them or their
   outfit colour.
3. A virtual gimbal moves the vertical **Green Frame** like a camera operator would: smooth,
   with a dead zone, speed limits and braking, snapping only on real scene cuts.
4. The vertical frames go to OBS or a stream in real time, or to an MP4 for exports and batches.

Capture, tracking and rendering run on separate threads that only exchange the newest value, so
a slow detector never stalls the 60 FPS output. Details: [ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Documentation

| | |
|---|---|
| [User manual](docs/USER_MANUAL.md) | Quick start, cameras, online videos, batch queue, OBS, Pro tuning, troubleshooting (also inside the app) |
| [OBS integration](docs/OBS_INTEGRATION.md) | One-click setup and manual configuration per OS |
| [Camera guides](docs/CAMERA_GUIDES.md) | Canon EOS M50 and other DSLRs, iPhone, Android, capture cards, network cameras |
| [Architecture](docs/ARCHITECTURE.md) | How it works: engine design, threading, capture, tracking, file formats, security |
| [Building](docs/BUILDING.md) | How it is built: toolchain, bundled native pieces, CI and the release pipeline |
| [iPhone and Android](docs/MOBILE.md) | The phone apps: what they do and how to build them |
| [Contributing](docs/CONTRIBUTING.md) | Setup, checks and code rules |
| [Docker](docker/README.md) | Headless worker (live/batch) and the ONNX model forge |
| [Release checklist](docs/RELEASE_CHECKLIST.md) | Decisions, credentials and manual QA before a public release |

## Repository layout

```
crates/holycrop-core      GUI-free engine (capture, inference, tracking, gimbal, export, batch)
crates/holycrop-outputs   Syphon / Spout2 / v4l2loopback / shared-memory / SRT sinks + OBS WebSocket v5
crates/holycrop-cli       headless `holycrop-cli`
apps/desktop/src-tauri      Tauri v2 desktop shell
apps/desktop/ui             Svelte 5 + Vite + Tailwind frontend
obs-plugin/                 optional OBS source plugin (shared memory)
apps/virtual-camera/macos   CoreMediaIO camera extension (requires Apple signing)
docker/                     headless worker + model forge images
docs/                       user and developer documentation
```

## Development

Prerequisites: [rustup](https://rustup.rs) (the pinned toolchain installs itself), Node.js ≥ 22.12,
pnpm 12, FFmpeg on `PATH`, and the
[Tauri v2 system dependencies](https://v2.tauri.app/start/prerequisites/) for your OS.

```bash
pnpm install          # frontend dependencies + Tauri CLI
pnpm tauri dev        # run the studio with hot reload
cargo test --workspace
pnpm run check        # svelte-check + ESLint + Prettier
pnpm tauri build      # produce installers for the current OS
```

Headless:

```bash
cargo run -p holycrop-cli -- run -i talk.mp4 --start 10:00 --end 11:00 --preset stage-speaker
cargo run -p holycrop-cli -- devices                                       # list cameras and their ids
cargo run -p holycrop-cli -- run -i "camera:ffmpeg:avfoundation:iPhone Camera" --syphon --obs   # live into OBS
cargo run -p holycrop-cli -- batch --urls links.txt --output-dir clips
```

AI tracking needs an ONNX person detector. The app downloads one in a click (*AI tracking* card
in the sidebar, or Pro mode → AI Engine): Megvii's YOLOX-Nano or YOLOX-Tiny (Apache-2.0), fetched
from the official release and verified by SHA-256. You can also import your own `.onnx`
(`docker/model-forge` exports Ultralytics YOLO models). Until a model is installed Holy Crop
frames the Red Zone with fixed framing.

## Status

Release builds target macOS 13.4+ (Apple Silicon and Intel), Windows 10/11 x64 and x86_64 Linux
with glibc 2.39+ (Ubuntu 24.04, Debian 13, Fedora 40 or newer).

CI builds and tests every platform on each push. Field testing on Intel and Apple Silicon Macs
with webcams, phone cameras (Continuity Camera, Webcam Plus) and OBS Virtual Camera shaped the
current capture pipeline; Windows and Linux are verified in CI. Code-signing and updater credentials are optional; see
[docs/RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md).

## Licence

Holy Crop is **source-available and free for non-commercial use** under the
[PolyForm Noncommercial License 1.0.0](LICENSE): personal, hobby, research and educational use,
and use by charities, churches and public institutions, are allowed; commercial use is not. The
OBS plugin is GPL-2.0-or-later and the model forge AGPL-3.0-or-later because of what they link
against, and every third-party component keeps its own licence — see
[LICENSING.md](LICENSING.md) and [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

Copyright 2026 Holy Crop contributors · orchestrated by
[isaacmateosv](https://github.com/isaacmateosv) ([AUTHORS.md](AUTHORS.md)).
