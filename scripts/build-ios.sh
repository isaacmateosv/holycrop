#!/usr/bin/env bash
# Creates the Xcode project and builds the iPhone app for the simulator (see docs/MOBILE.md).
# Open apps/mobile/ios/HolyCrop.xcodeproj afterwards to run it on your own iPhone.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root/apps/mobile/ios"
command -v xcodegen >/dev/null || { echo "Install XcodeGen first: brew install xcodegen" >&2; exit 1; }
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
xcodegen generate
xcodebuild -project HolyCrop.xcodeproj -scheme HolyCrop -configuration "${1:-Debug}" \
  -destination 'generic/platform=iOS Simulator' -derivedDataPath "$root/target/ios-app" build
echo "Built: $root/target/ios-app/Build/Products/${1:-Debug}-iphonesimulator/HolyCrop.app"
