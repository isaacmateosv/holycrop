# syntax=docker/dockerfile:1.7
#
# Holy Crop headless worker: `holycrop-cli` with FFmpeg and a SHA-256-verified yt-dlp.
# Live mode reframes an SRT/RTSP/RTMP/HLS/online source into SRT, UDP or RTMP outputs; batch
# mode processes a manifest or URL list into vertical clips.
#
#   docker build -f docker/headless-worker/Dockerfile -t holycrop-worker .
#   docker run --rm holycrop-worker info
#
# See docker/docker-compose.yml for ready-made live and batch services.

ARG RUST_IMAGE=rust:1.100-slim-trixie
ARG RUNTIME_IMAGE=debian:trixie-slim

FROM ${RUST_IMAGE} AS build
# bindgen (v4l2 bindings) needs libclang; mozjpeg's x86 SIMD code is assembled with nasm.
RUN apt-get update \
    && apt-get install -y --no-install-recommends libclang-dev nasm \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
# rust-toolchain.toml pins the exact toolchain; rustup installs it on first use.
COPY rust-toolchain.toml rustfmt.toml clippy.toml Cargo.toml Cargo.lock ./
COPY crates crates
COPY apps/desktop/src-tauri/Cargo.toml apps/desktop/src-tauri/Cargo.toml
# The desktop crate is a workspace member but is not built here; a stub keeps cargo's
# workspace resolution happy without pulling in Tauri's system dependencies.
RUN mkdir -p apps/desktop/src-tauri/src \
    && echo 'fn main() {}' > apps/desktop/src-tauri/src/main.rs \
    && echo 'fn main() {}' > apps/desktop/src-tauri/build.rs
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p holycrop-cli \
    && install -Dm755 target/release/holycrop-cli /out/holycrop-cli

FROM ${RUNTIME_IMAGE}
RUN apt-get update \
    && apt-get install -y --no-install-recommends ffmpeg ca-certificates tini \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/holycrop-cli /usr/local/bin/holycrop-cli
# Licences and third-party notices travel with every copy of the binary.
COPY LICENSE LICENSING.md AUTHORS.md THIRD_PARTY_LICENSES.md /usr/share/doc/holycrop/
COPY licenses /usr/share/doc/holycrop/licenses

# Bake a verified yt-dlp; `holycrop-cli resolver install` at runtime installs a newer one
# into /data/bin, which takes precedence.
RUN holycrop-cli resolver --data-dir /opt/holycrop install \
    && chmod -R a+rX /opt/holycrop
ENV HOLYCROP_YTDLP=/opt/holycrop/bin/yt-dlp \
    HOLYCROP_HOME=/data \
    HOLYCROP_LOG=info

RUN useradd --create-home --uid 10001 holycrop \
    && mkdir -p /data /work /output \
    && chown holycrop /data /work /output
USER holycrop
WORKDIR /work
VOLUME ["/data"]

ENTRYPOINT ["/usr/bin/tini", "--", "holycrop-cli"]
CMD ["info"]
