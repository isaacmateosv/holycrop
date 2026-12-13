# Holy Crop Camera — macOS CoreMediaIO camera extension

`HolyCropCamera/` contains a CoreMediaIO system extension that presents Holy Crop's 9:16
output as a regular camera named **Holy Crop Camera** in Zoom, TikTok Live Studio, Instagram,
FaceTime, browsers and OBS. It reads the same shared-memory frame ring as the OBS plugin, so
the extension stays tiny and never touches the tracking pipeline.

## Why it is not built by default

Camera extensions must be signed with an Apple Developer team, carry the
`com.apple.developer.system-extension.install` entitlement in the host app, be notarized, and
live inside `Holy Crop.app/Contents/Library/SystemExtensions/`. Local unsigned builds can't
activate them, so Holy Crop falls back to Syphon or the local SRT stream (which also feed OBS).

## Building a signed extension

1. In Xcode, add a **Camera Extension** target to a wrapper project (or `xcodegen` spec) with
   bundle id `com.holycrop.studio.camera`, deployment target macOS 13.0, and replace the
   template sources with the files in `HolyCropCamera/` (set `VSShm.h` as the bridging header).
2. Enable the **App Sandbox** and an **App Group** for both the extension and the host app,
   e.g. `$(TeamIdentifierPrefix)com.holycrop`.
3. Set `HolyCropSharedMemoryName` in the extension's `Info.plist` to
   `<TeamID>.com.holycrop/vcam` — sandboxed processes may only open POSIX shared memory whose
   name starts with their app group — and configure the same name for the app's
   **Holy Crop Camera** output (`SinkConfig::VirtualCamera { name }`).
4. Embed the built `.systemextension` in `Holy Crop.app/Contents/Library/SystemExtensions/`
   and activate it from the app with `OSSystemExtensionRequest.activationRequest(...)`.
5. Sign everything with your Developer ID and notarize (see `.github/workflows/release.yml`).

## Type-checking without signing

```bash
cd apps/virtual-camera/macos/HolyCropCamera
xcrun swiftc -typecheck -sdk "$(xcrun --show-sdk-path --sdk macosx)" -target arm64-apple-macos13.0 \
  -import-objc-header VSShm.h main.swift CameraExtension.swift SharedFrameReader.swift
```

## Windows

Windows 11 can host a virtual camera through `MFCreateVirtualCamera` with a COM media source.
That source would read the same `Local\holycrop-live` mapping; until it ships, use Spout2 or
OBS's own virtual camera fed by the Holy Crop Spout2 source.
