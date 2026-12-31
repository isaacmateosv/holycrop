# Building Holy Crop

This guide explains how Holy Crop is put together, from a source checkout to the signed installers
on the releases page. [ARCHITECTURE.md](ARCHITECTURE.md) explains how the engine works at run
time; this file covers the toolchain, the bundled native pieces and the release pipeline.

## The stack at a glance

| Layer | Technology | Why |
|---|---|---|
| Engine | Rust (pinned in `rust-toolchain.toml`), no GUI dependencies | One engine for the desktop app, the CLI and the Docker worker; predictable latency |
| Video I/O | Bundled LGPL FFmpeg 9.x as separate sidecar programs | Every camera, file, stream and encoder through one tool, without linking (L)GPL code |
| AI | ONNX Runtime through `ort`, YOLOX person detectors | CoreML / DirectML / CPU from the same model file |
| Desktop shell | Tauri v2 | Small native app around the system web view, IPC to the engine |
| UI | Svelte 5 (runes), Vite 8, Tailwind v4 | Fast reactive UI; geometry mirrors the engine maths |
| Outputs | Syphon, Spout2, v4l2loopback, shared memory, SRT/UDP/RTMP | Zero-copy into OBS on every OS |

## Building from source

Prerequisites: [rustup](https://rustup.rs), Node.js ≥ 22.12, pnpm 12 and the
[Tauri v2 system dependencies](https://v2.tauri.app/start/prerequisites/) for your OS. FFmpeg on
`PATH` is enough for development; release builds bundle their own.

```bash
pnpm install                 # UI dependencies and the Tauri CLI
pnpm tauri dev               # the studio with hot reload
pnpm tauri build             # installers for this OS (.app/.dmg, .msi/.exe, .deb/.rpm/.AppImage)
cargo run -p holycrop-cli -- info
```

Run the Tauri CLI from the repository root: it finds `apps/desktop/src-tauri`, and its
before-dev/build hooks run in `apps/desktop/ui`.

The iPhone and Android apps have their own guide: [MOBILE.md](MOBILE.md).

Quality gates (all enforced in CI):

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm run check               # svelte-check (warnings fail), ESLint, Prettier
python3 scripts/third-party-licenses.py   # regenerate THIRD_PARTY_LICENSES.md after dependency changes
```

`HOLYCROP_HOME=<dir>` isolates all app data (handy for experiments and tests);
`HOLYCROP_LOG=debug` raises logging.

## Native pieces and how each target gets them

| Piece | macOS arm64 | macOS x86_64 | Windows x64 | Linux x86_64 |
|---|---|---|---|---|
| ONNX Runtime | static (`ort` download-binaries) + CoreML | `libonnxruntime.dylib` in `Contents/Frameworks`, loaded at run time (`scripts/fetch-onnxruntime-macos-x64.sh`) | static + DirectML | static |
| FFmpeg sidecars | `scripts/build-ffmpeg.sh aarch64-apple-darwin` | `… x86_64-apple-darwin` | `… x86_64-pc-windows-msvc` (MSYS2) | `… x86_64-unknown-linux-gnu` |
| Texture sharing | `Syphon.framework` (`scripts/build-syphon.sh`) | same | Spout2 (built in, D3D11) | v4l2loopback (kernel module on the user's machine) |
| Minimum OS | macOS 13.4 | macOS 13.4 | Windows 10 | glibc 2.39 (Ubuntu 24.04+) |

Notes that explain otherwise surprising build settings:

* **macOS 13.4 minimum.** The prebuilt static ONNX Runtime is compiled for 13.4 and calls
  `__isPlatformVersionAtLeast`, so `apps/desktop/src-tauri/build.rs` links the compiler-rt
  archive (`libclang_rt.osx.a`) on Apple Silicon.
* **Ubuntu 24.04 for Linux builds.** The ONNX Runtime archive needs glibc 2.38+ and GCC 13's
  libstdc++.
* **FFmpeg as sidecars, never linked.** `build-ffmpeg.sh` downloads the newest stable FFmpeg
  (GPG-verified), configures it with `--disable-gpl --disable-nonfree --enable-version3
  --disable-autodetect`, adds dav1d, OpenH264 and libsrt, refuses to finish unless FFmpeg reports
  an LGPL licence, and copies the licence texts of exactly what it linked into
  `binaries/licenses/ffmpeg/`.
* **Icons** come from the SVG masters in `assets/` (`scripts/generate-icons.sh`).

## Continuous integration

`.github/workflows/ci.yml` runs on every push and pull request:

1. `cargo fmt`, then `cargo clippy -D warnings` and `cargo test --workspace` on macOS (Apple
   Silicon), Windows and Ubuntu 24.04, plus an Intel macOS clippy cross-check.
2. The third-party licence notices must match the dependency tree.
3. The UI checks and production build.
4. An end-to-end run: the CLI exports a clip, processes a batch list and publishes a live
   shared-memory ring that the C++ OBS plugin reader consumes.
5. The headless worker Docker image builds and runs `info`.

`.github/workflows/ffmpeg.yml` builds the four FFmpeg targets (cached per FFmpeg version and
script hash) and rebuilds weekly so a new FFmpeg release is picked up before the next app release.

## Release pipeline

Pushing a tag `vX.Y.Z` that matches the workspace version starts `.github/workflows/release.yml`:

1. **Draft release** created on GitHub (never published automatically).
2. **Bundled FFmpeg** for every target (reused from the cache when unchanged).
3. **Desktop** builds through `tauri-action` on macOS (arm64 and x86_64), Windows and Linux.
   `scripts/release-config.mjs` writes the per-target Tauri overrides: frameworks to embed,
   the FFmpeg sidecars and their licences, signing and updater settings.
4. **SHA256SUMS** for every uploaded file.
5. **Worker images** for linux/amd64 and linux/arm64 pushed to
   `ghcr.io/isaacmateosv/holycrop-worker` as one multi-arch tag.

The draft is reviewed and published by hand (see [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md)).

### Signing

* **macOS without an Apple Developer ID** (the current state): bundles are ad-hoc signed with the
  hardened runtime off. Users open the first launch through System Settings → Privacy & Security →
  **Open Anyway**. Adding `APPLE_CERTIFICATE`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`,
  `APPLE_PASSWORD` and `APPLE_TEAM_ID` secrets switches the same pipeline to Developer ID signing
  and notarization.
* **Updater**: registered only when `TAURI_SIGNING_PRIVATE_KEY` (secret) and
  `TAURI_UPDATER_PUBKEY` (variable) exist; the release then also carries `latest.json`.
* **Windows**: unsigned installers unless a code-signing certificate is configured; SmartScreen
  shows *More info → Run anyway*.

### Verifying a download

```bash
shasum -a 256 -c SHA256SUMS --ignore-missing     # macOS / Linux
```

## How the project was built

Holy Crop was developed in six phases, each ending with the full quality gates green:

1. Workspace, Tauri v2 shell, Svelte UI and icons.
2. The computer-vision core: ONNX inference, ByteTrack tracking, subject locking, scene cuts and
   the virtual gimbal, all covered by unit tests on synthetic data.
3. Inputs (cameras, files, streams, yt-dlp links), the batch queue and the CLI.
4. Output sinks and the OBS WebSocket v5 integration.
5. The desktop experience: Simple and Pro modes, batch drawer, tray and notifications.
6. Docker images, documentation and CI/CD.

Field testing on real machines then drove the release hardening: Apple Silicon linking and
signing, the built-in YOLOX model catalog, the hidden-until-drawn startup window, and camera
capture that addresses AVFoundation devices by name and negotiates a mode each device supports.
